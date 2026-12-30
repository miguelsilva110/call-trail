use std::collections::BTreeMap;

use rayon::prelude::*;

use super::index::Index;
use super::parse::{
    CallKind, CallSite, JavaFile, JavaMethod, Receiver, TypeDecl, TypeKind, method_id,
};
use crate::model::{Confidence, Link, MethodId};

pub trait Resolver: Send + Sync {
    fn resolve(&self, files: &[JavaFile], index: &Index<'_>) -> Vec<Link>;
}

pub struct TypeTrackingResolver;

struct Cx<'a, 'i> {
    index: &'i Index<'a>,
    file: &'a JavaFile,
    ty: &'a TypeDecl,
    method: &'a JavaMethod,
}

impl Resolver for TypeTrackingResolver {
    fn resolve(&self, files: &[JavaFile], index: &Index<'_>) -> Vec<Link> {
        let all: Vec<Link> = files
            .par_iter()
            .flat_map_iter(|file| {
                let mut links = Vec::new();
                for ty in &file.types {
                    for method in &ty.methods {
                        let cx = Cx {
                            index,
                            file,
                            ty,
                            method,
                        };
                        let from = method_id(&ty.fqcn, method);
                        for call in &method.calls {
                            links.extend(links_for_call(&cx, &from, call));
                        }
                    }
                }
                links
            })
            .collect();
        dedupe(all)
    }
}

fn dedupe(links: Vec<Link>) -> Vec<Link> {
    let mut map: BTreeMap<(MethodId, u32, MethodId), Confidence> = BTreeMap::new();
    for l in links {
        let key = (l.from, l.line, l.to);
        match map.get(&key) {
            Some(Confidence::Certain) => {}
            _ => {
                map.insert(key, l.confidence);
            }
        }
    }
    map.into_iter()
        .map(|((from, line, to), confidence)| Link {
            from,
            to,
            line,
            confidence,
        })
        .collect()
}

fn links_for_call(cx: &Cx, from: &str, call: &CallSite) -> Vec<Link> {
    let (targets, exact) = call_targets(cx, call);
    let certain =
        targets.len() == 1 && exact && !call.in_lambda && call.kind != CallKind::MethodRef;
    targets
        .into_iter()
        .map(|to| Link {
            from: from.to_string(),
            to,
            line: call.line,
            confidence: if certain {
                Confidence::Certain
            } else {
                Confidence::Probable
            },
        })
        .collect()
}

/// Targets of a call, and whether the receiver's type was exact.
fn call_targets(cx: &Cx, call: &CallSite) -> (Vec<MethodId>, bool) {
    let index = cx.index;
    if call.kind == CallKind::Constructor {
        let Receiver::Name(t) = &call.receiver else {
            return (Vec::new(), false);
        };
        return match index.resolve_type(t, cx.file, cx.ty) {
            Some(t) => (index.declared(&t, "<init>", Some(call.arg_count)), true),
            None => (Vec::new(), false),
        };
    }

    let arg_count = (call.kind == CallKind::Method).then_some(call.arg_count);
    let mut targets: Vec<MethodId> = Vec::new();
    let mut exact = true;
    for (t, e) in receiver_types(cx, call) {
        exact &= e;
        if call.name == "<init>" {
            targets.extend(index.declared(&t, "<init>", None));
        } else {
            targets.extend(on_type(index, &t, &call.name, arg_count));
        }
    }
    if targets.is_empty() && call.receiver == Receiver::None {
        for outer in index.outer_types(&cx.ty.fqcn) {
            targets = on_type(index, &outer, &call.name, arg_count);
            if !targets.is_empty() {
                break;
            }
        }
    }
    targets.sort();
    targets.dedup();
    (targets, exact)
}

fn on_type(index: &Index, t: &str, name: &str, arg_count: Option<usize>) -> Vec<MethodId> {
    let abstract_like = matches!(
        index.kind(t),
        Some((TypeKind::Interface, _)) | Some((_, true))
    );
    if !abstract_like {
        return index.methods_named(t, name, arg_count);
    }
    let mut out: Vec<MethodId> = index
        .implementations(t)
        .iter()
        .flat_map(|i| index.methods_named(i, name, arg_count))
        .collect();
    if out.is_empty() {
        out = index.methods_named(t, name, arg_count);
    }
    out
}

fn resolved(cx: &Cx, name: &str, exact: bool) -> Vec<(String, bool)> {
    cx.index
        .resolve_type(name, cx.file, cx.ty)
        .map(|t| vec![(t, exact)])
        .unwrap_or_default()
}

fn receiver_types(cx: &Cx, call: &CallSite) -> Vec<(String, bool)> {
    let index = cx.index;
    match &call.receiver {
        Receiver::None | Receiver::This => vec![(cx.ty.fqcn.clone(), true)],
        Receiver::Super => index
            .superclass(&cx.ty.fqcn)
            .map(|t| vec![(t, true)])
            .unwrap_or_default(),
        Receiver::Name(x) => name_type(cx, x, call.byte),
        Receiver::ThisField(x) => match field_type(cx, x) {
            Some(Some(t)) => vec![(t, true)],
            _ => Vec::new(),
        },
        Receiver::Call(inner) => {
            let mut out: Vec<(String, bool)> = Vec::new();
            if inner.kind == CallKind::Constructor {
                if let Receiver::Name(t) = &inner.receiver {
                    out.extend(resolved(cx, t, false));
                }
                return out;
            }
            for id in call_targets(cx, inner).0 {
                let Some((file, decl, m)) = index.method(&id) else {
                    continue;
                };
                let Some(rt) = &m.return_type else { continue };
                if let Some(t) = index.resolve_type(rt, file, decl)
                    && !out.iter().any(|(o, _)| *o == t)
                {
                    out.push((t, false));
                }
            }
            out
        }
        Receiver::Unknown => Vec::new(),
    }
}

fn field_type(cx: &Cx, name: &str) -> Option<Option<String>> {
    if let Some(found) = cx.index.find_field(&cx.ty.fqcn, name) {
        return Some(found);
    }
    cx.index
        .outer_types(&cx.ty.fqcn)
        .iter()
        .find_map(|o| cx.index.find_field(o, name))
}

fn name_type(cx: &Cx, x: &str, byte: usize) -> Vec<(String, bool)> {
    if let Some(l) = cx
        .method
        .locals
        .iter()
        .rfind(|l| l.name == x && l.byte < byte)
    {
        return match &l.type_name {
            Some(t) => resolved(cx, t, !l.inferred),
            None => Vec::new(),
        };
    }
    if let Some(p) = cx.method.params.iter().find(|p| p.name == x) {
        return resolved(cx, &p.type_name, true);
    }
    if let Some(found) = field_type(cx, x) {
        return found.map(|t| vec![(t, true)]).unwrap_or_default();
    }
    resolved(cx, x, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::java::parse::parse_java;

    fn run(srcs: &[&str]) -> Vec<Link> {
        let files: Vec<JavaFile> = srcs
            .iter()
            .enumerate()
            .map(|(i, s)| parse_java(&format!("F{i}.java"), s))
            .collect();
        let index = Index::build(&files);
        TypeTrackingResolver.resolve(&files, &index)
    }

    fn fmt(links: &[Link]) -> Vec<String> {
        let mut v: Vec<String> = links
            .iter()
            .map(|l| {
                format!(
                    "{}->{} {}",
                    l.from.replace("com.a.", ""),
                    l.to.replace("com.a.", ""),
                    match l.confidence {
                        Confidence::Certain => "certain",
                        Confidence::Probable => "probable",
                    }
                )
            })
            .collect();
        v.sort();
        v
    }

    fn check(srcs: &[&str], expected: &[&str]) {
        assert_eq!(fmt(&run(srcs)), expected);
    }

    #[test]
    fn field_receiver_certain() {
        check(
            &[
                "package com.a; class OrderService { void create() {} }",
                "package com.a; class C { private final OrderService orderService; void post() { orderService.create(); } }",
            ],
            &["C#post()->OrderService#create() certain"],
        );
    }

    #[test]
    fn interface_single_impl_links_to_impl() {
        check(
            &[
                "package com.a; interface OrderService { Order create(CreateOrder c); }",
                "package com.a; class OrderServiceImpl implements OrderService { public Order create(CreateOrder c) { return null; } }",
                "package com.a; class C { OrderService s; void post(CreateOrder c) { s.create(c); } }",
            ],
            &["C#post(CreateOrder)->OrderServiceImpl#create(CreateOrder) certain"],
        );
    }

    #[test]
    fn interface_two_impls_probable() {
        check(
            &[
                "package com.a; interface EventPublisher { void publish(Object e); }",
                "package com.a; class KafkaPublisher implements EventPublisher { public void publish(Object e) {} }",
                "package com.a; class LogPublisher implements EventPublisher { public void publish(Object e) {} }",
                "package com.a; class C { EventPublisher p; void m(Object e) { p.publish(e); } }",
            ],
            &[
                "C#m(Object)->KafkaPublisher#publish(Object) probable",
                "C#m(Object)->LogPublisher#publish(Object) probable",
            ],
        );
    }

    #[test]
    fn interface_without_impl_links_to_interface() {
        check(
            &[
                "package com.a; interface OrderRepository { Order save(Order o); }",
                "package com.a; class C { OrderRepository repo; void m(Order o) { repo.save(o); } }",
            ],
            &["C#m(Order)->OrderRepository#save(Order) certain"],
        );
    }

    #[test]
    fn same_simple_name_resolved_by_import() {
        let links = fmt(&run(&[
            "package com.a; class Repo { void find() {} }",
            "package com.b; public class Repo { public void find() {} }",
            "package com.a; import com.b.Repo; class C { Repo r; void m() { r.find(); } }",
        ]));
        assert_eq!(
            links,
            ["com.a.C#m()->com.b.Repo#find() certain".replace("com.a.", "")]
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn same_package_and_wildcard_import() {
        check(
            &[
                "package com.b; public class Helper { public void help() {} }",
                "package com.c; class Local { void go() {} }",
                "package com.c; import com.b.*; class C { Helper h; Local l; void m() {\n h.help();\n l.go();\n } }",
            ],
            &[
                "com.c.C#m()->com.b.Helper#help() certain",
                "com.c.C#m()->com.c.Local#go() certain",
            ],
        );
    }

    #[test]
    fn overloads_same_arg_count_probable() {
        check(
            &[
                "package com.a; class Repo { void find(String a) {} void find(Long a) {} void find(String a, String b) {} }",
                "package com.a; class C { Repo r; void m(String x) { r.find(x); } }",
            ],
            &[
                "C#m(String)->Repo#find(Long) probable",
                "C#m(String)->Repo#find(String) probable",
            ],
        );
    }

    #[test]
    fn inherited_method_resolved_in_superclass() {
        check(
            &[
                "package com.a; class Base { void m() {} }",
                "package com.a; class Sub extends Base { }",
                "package com.a; class C { Sub s; void run() { s.m(); } }",
            ],
            &["C#run()->Base#m() certain"],
        );
    }

    #[test]
    fn local_shadows_field() {
        check(
            &[
                "package com.a; class Foo { void go() {} }",
                "package com.a; class Bar { void go() {} }",
                "package com.a; class C { Bar repo; void m() { Foo repo = null; repo.go(); } }",
            ],
            &["C#m()->Foo#go() certain"],
        );
    }

    #[test]
    fn var_with_new_is_probable() {
        check(
            &[
                "package com.a; class Foo { void go() {} }",
                "package com.a; class C { void m() { var f = new Foo(); f.go(); } }",
            ],
            &["C#m()->Foo#go() probable"],
        );
    }

    #[test]
    fn var_without_new_dropped() {
        check(
            &[
                "package com.a; class Foo { void go() {} }",
                "package com.a; class C { void m() { var f = make(); f.go(); } }",
            ],
            &[],
        );
    }

    #[test]
    fn chained_call_uses_return_type() {
        check(
            &[
                "package com.a; class A { C b() { return null; } }",
                "package com.a; class C { void c() {} }",
                "package com.a; class X { A a; void m() { a.b().c(); } }",
            ],
            &["X#m()->A#b() certain", "X#m()->C#c() probable"],
        );
    }

    #[test]
    fn call_in_lambda_probable() {
        check(
            &[
                "package com.a; class Repo { void save(Order o) {} }",
                "package com.a; class C { Repo repo; void m(List<Order> items) { items.forEach(x -> repo.save(x)); } }",
            ],
            &["C#m(List)->Repo#save(Order) probable"],
        );
    }

    #[test]
    fn lambda_parameter_receiver_dropped() {
        check(
            &[
                "package com.a; class Repo { void save(Order o) {} }",
                "package com.a; class C { Repo repo; void m(List<Repo> items) { items.forEach(repo -> repo.save(null)); } }",
            ],
            &[],
        );
    }

    #[test]
    fn for_each_variable_typed() {
        check(
            &[
                "package com.a; class Foo { void go() {} }",
                "package com.a; class C { void m(List<Foo> fs) { for (Foo f : fs) { f.go(); } } }",
            ],
            &["C#m(List)->Foo#go() certain"],
        );
    }

    #[test]
    fn external_types_dropped() {
        check(
            &[
                "package com.a; class C { void m(Order o) { String s = \"\"; s.trim(); List<Order> l = null; l.add(o); } }",
            ],
            &[],
        );
    }

    #[test]
    fn no_receiver_and_static_calls_certain() {
        check(
            &[
                "package com.a; class U { static void help() {} }",
                "package com.a; class C { void a() {\n b();\n U.help();\n }\n void b() {} }",
            ],
            &["C#a()->C#b() certain", "C#a()->U#help() certain"],
        );
    }

    #[test]
    fn constructor_links_only_when_declared() {
        check(
            &[
                "package com.a; class P { P(String s) {} }",
                "package com.a; class Q { }",
                "package com.a; class C { void m() { new P(\"x\"); new Q(); } }",
            ],
            &["C#m()->P#<init>(String) certain"],
        );
    }

    #[test]
    fn method_reference_probable() {
        check(
            &[
                "package com.a; class OrderMapper { Dto toDto(Order o) { return null; } }",
                "package com.a; class C { void m(List<Order> l) { l.forEach(OrderMapper::toDto); } }",
            ],
            &["C#m(List)->OrderMapper#toDto(Order) probable"],
        );
    }

    #[test]
    fn super_and_this_calls() {
        check(
            &[
                "package com.a; class Base { void init() {} }",
                "package com.a; class Sub extends Base { void init() {} void m() { super.init(); this.init(); } }",
            ],
            &[
                "Sub#m()->Base#init() certain",
                "Sub#m()->Sub#init() certain",
            ],
        );
    }

    #[test]
    fn link_line_is_call_line() {
        let links = run(&[
            "package com.a; class S { void go() {} }",
            "package com.a; class C { S s; void m() {\n\n s.go();\n } }",
        ]);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].line, 3);
    }
}
