use std::collections::HashMap;

use crate::model::{Confidence, Link};

use super::index::{GoIndex, TyRef, real_dir};
use super::parse::{GoCall, GoFile, GoFunc, GoRecv, func_id};

pub(super) struct Resolved {
    pub(super) id: String,
    pub(super) conf: Confidence,
    pub(super) ret: Option<TyRef>,
}

pub fn resolve_go(files: &[GoFile], ix: &GoIndex) -> Vec<Link> {
    let mut out: Vec<Link> = Vec::new();
    let mut seen: HashMap<(String, String, u32), usize> = HashMap::new();
    for f in files {
        for fun in &f.funcs {
            let from = func_id(f, fun);
            for c in &fun.calls {
                for r in call_targets(ix, f, fun, c) {
                    let key = (from.clone(), r.id.clone(), c.line);
                    match seen.get(&key) {
                        Some(&i) => {
                            if r.conf == Confidence::Certain {
                                out[i].confidence = Confidence::Certain;
                            }
                        }
                        None => {
                            seen.insert(key, out.len());
                            out.push(Link {
                                from: from.clone(),
                                to: r.id,
                                line: c.line,
                                confidence: r.conf,
                            });
                        }
                    }
                }
            }
        }
    }
    out
}

pub(super) fn has_var(f: &GoFunc, name: &str) -> bool {
    f.locals.iter().any(|l| l.name == name)
        || f.params.iter().any(|p| p.name == name)
        || f.recv.as_ref().is_some_and(|r| r.name == name)
}

pub(super) fn var_ty(ix: &GoIndex, file: &GoFile, f: &GoFunc, name: &str) -> Option<TyRef> {
    if let Some(l) = f.locals.iter().rev().find(|l| l.name == name) {
        if !l.ty.is_empty() {
            return ix.resolve_ty(file, &l.ty);
        }
        let (q, fname) = l.from_call.as_ref()?;
        let dir = match q {
            Some(q) => ix.import_dir(file, q)?,
            None => real_dir(file),
        };
        let t = ix.func(&dir, fname)?;
        return ix.resolve_ty(t.file, &t.func.ret);
    }
    if let Some(p) = f.params.iter().find(|p| p.name == name) {
        return ix.resolve_ty(file, &p.ty);
    }
    f.recv
        .as_ref()
        .filter(|r| r.name == name)
        .and_then(|r| ix.resolve_ty(file, &r.ty))
}

pub(super) fn path_ty(ix: &GoIndex, file: &GoFile, f: &GoFunc, path: &[String]) -> Option<TyRef> {
    let (first, rest) = path.split_first()?;
    let mut t = var_ty(ix, file, f, first)?;
    for field in rest {
        t = ix.field_ty(&t, field)?;
    }
    Some(t)
}

fn methods_on(ix: &GoIndex, t: &TyRef, name: &str) -> Vec<Resolved> {
    if ix.is_interface(t) {
        let impls = ix.implementers(t);
        let conf = if impls.len() == 1 {
            Confidence::Certain
        } else {
            Confidence::Probable
        };
        impls
            .iter()
            .filter_map(|i| ix.method(i, name))
            .map(|m| Resolved {
                id: m.id.clone(),
                conf: conf.clone(),
                ret: ix.resolve_ty(m.file, &m.func.ret),
            })
            .collect()
    } else {
        ix.method(t, name)
            .map(|m| Resolved {
                id: m.id.clone(),
                conf: Confidence::Certain,
                ret: ix.resolve_ty(m.file, &m.func.ret),
            })
            .into_iter()
            .collect()
    }
}

pub(super) fn call_targets(ix: &GoIndex, file: &GoFile, f: &GoFunc, c: &GoCall) -> Vec<Resolved> {
    let mut out = match &c.receiver {
        GoRecv::None => ix
            .func(&real_dir(file), &c.name)
            .map(|t| Resolved {
                id: t.id.clone(),
                conf: Confidence::Certain,
                ret: ix.resolve_ty(t.file, &t.func.ret),
            })
            .into_iter()
            .collect(),
        GoRecv::Ident(x) => {
            if has_var(f, x) {
                match var_ty(ix, file, f, x) {
                    Some(t) => methods_on(ix, &t, &c.name),
                    None => Vec::new(),
                }
            } else if let Some(dir) = ix.import_dir(file, x) {
                ix.func(&dir, &c.name)
                    .map(|t| Resolved {
                        id: t.id.clone(),
                        conf: Confidence::Certain,
                        ret: ix.resolve_ty(t.file, &t.func.ret),
                    })
                    .into_iter()
                    .collect()
            } else {
                Vec::new()
            }
        }
        GoRecv::Selector(path) => match path_ty(ix, file, f, path) {
            Some(t) => methods_on(ix, &t, &c.name),
            None => Vec::new(),
        },
        GoRecv::Call(inner) => call_targets(ix, file, f, inner)
            .into_iter()
            .filter_map(|r| r.ret)
            .flat_map(|t| methods_on(ix, &t, &c.name))
            .map(|mut r| {
                r.conf = Confidence::Probable;
                r
            })
            .collect(),
        GoRecv::Unknown => Vec::new(),
    };
    if c.in_literal {
        for r in &mut out {
            r.conf = Confidence::Probable;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::go::parse::parse_go;

    fn links(files: &[(&str, &str)]) -> Vec<(String, String, Confidence)> {
        let parsed: Vec<GoFile> = files.iter().map(|(p, t)| parse_go(p, t)).collect();
        let ix = GoIndex::build(&parsed, Some("example.com/shop"));
        resolve_go(&parsed, &ix)
            .into_iter()
            .map(|l| (l.from, l.to, l.confidence))
            .collect()
    }

    fn has(l: &[(String, String, Confidence)], from: &str, to: &str, c: Confidence) -> bool {
        l.iter().any(|x| x.0 == from && x.1 == to && x.2 == c)
    }

    #[test]
    fn field_call_resolves_certain() {
        let l = links(&[(
            "a/a.go",
            "package a\ntype S struct{ st *Store }\ntype Store struct{}\nfunc (s *S) Run() { s.st.Save() }\nfunc (t *Store) Save() {}\n",
        )]);
        assert!(has(&l, "a.S.Run", "a.Store.Save", Confidence::Certain));
    }

    #[test]
    fn param_and_local_call() {
        let l = links(&[(
            "a/a.go",
            "package a\ntype T struct{}\nfunc (t T) Go() {}\nfunc F(p T) {\n  p.Go()\n  q := &T{}\n  q.Go()\n}\n",
        )]);
        assert_eq!(l.iter().filter(|x| x.1 == "a.T.Go").count(), 2);
    }

    #[test]
    fn receiver_method_call_on_unknown_external_type_gives_no_link() {
        let l = links(&[(
            "a/a.go",
            "package a\nfunc F(w http.ResponseWriter) { w.Write(nil) }\n",
        )]);
        assert!(l.is_empty());
    }

    #[test]
    fn package_qualified_call_uses_import_alias() {
        let l = links(&[
            (
                "a/a.go",
                "package a\nimport st \"example.com/shop/internal/store\"\nfunc F() { st.Open() }\n",
            ),
            ("internal/store/s.go", "package store\nfunc Open() {}\n"),
        ]);
        assert!(has(&l, "a.F", "internal/store.Open", Confidence::Certain));
    }

    #[test]
    fn same_function_name_in_two_dirs_does_not_collide() {
        let l = links(&[
            ("a/a.go", "package a\nfunc Run() {}\nfunc F() { Run() }\n"),
            ("b/b.go", "package b\nfunc Run() {}\n"),
        ]);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].1, "a.Run");
    }

    #[test]
    fn interface_one_impl_certain() {
        let l = links(&[(
            "a/a.go",
            "package a\ntype Store interface{ Save() }\ntype Pg struct{}\nfunc (p *Pg) Save() {}\ntype S struct{ st Store }\nfunc (s *S) Run() { s.st.Save() }\n",
        )]);
        assert!(has(&l, "a.S.Run", "a.Pg.Save", Confidence::Certain));
    }

    #[test]
    fn interface_two_impls_probable_each() {
        let l = links(&[(
            "a/a.go",
            "package a\ntype Store interface{ Save() }\ntype Pg struct{}\nfunc (p *Pg) Save() {}\ntype Mem struct{}\nfunc (m *Mem) Save() {}\ntype S struct{ st Store }\nfunc (s *S) Run() { s.st.Save() }\n",
        )]);
        assert!(has(&l, "a.S.Run", "a.Pg.Save", Confidence::Probable));
        assert!(has(&l, "a.S.Run", "a.Mem.Save", Confidence::Probable));
    }

    #[test]
    fn struct_missing_a_method_is_not_an_implementer() {
        let l = links(&[(
            "a/a.go",
            "package a\ntype Store interface{ Save(); Load() }\ntype Pg struct{}\nfunc (p *Pg) Save() {}\ntype S struct{ st Store }\nfunc (s *S) Run() { s.st.Save() }\n",
        )]);
        assert!(l.is_empty());
    }

    #[test]
    fn embedded_struct_promotes_method() {
        let l = links(&[(
            "a/a.go",
            "package a\ntype B struct{}\nfunc (b *B) M() {}\ntype A struct{ *B }\nfunc F(a *A) { a.M() }\n",
        )]);
        assert!(has(&l, "a.F", "a.B.M", Confidence::Certain));
    }

    #[test]
    fn call_in_func_literal_is_probable() {
        let l = links(&[(
            "a/a.go",
            "package a\ntype T struct{}\nfunc (t T) Go() {}\nfunc F(p T) { go func() { p.Go() }() }\n",
        )]);
        assert!(has(&l, "a.F", "a.T.Go", Confidence::Probable));
    }

    #[test]
    fn constructor_return_type_types_the_local() {
        let l = links(&[
            (
                "internal/orders/o.go",
                "package orders\ntype Service struct{}\nfunc NewService() *Service { return nil }\nfunc (s *Service) Create() {}\n",
            ),
            (
                "main.go",
                "package main\nimport \"example.com/shop/internal/orders\"\nfunc Run() { s := orders.NewService(); s.Create() }\n",
            ),
        ]);
        assert!(has(
            &l,
            "main.Run",
            "internal/orders.NewService",
            Confidence::Certain
        ));
        assert!(has(
            &l,
            "main.Run",
            "internal/orders.Service.Create",
            Confidence::Certain
        ));
    }

    #[test]
    fn chained_call_is_probable() {
        let l = links(&[(
            "a/a.go",
            "package a\ntype B struct{}\nfunc (b *B) End() {}\ntype A struct{}\nfunc (a *A) Next() *B { return nil }\nfunc F(a *A) { a.Next().End() }\n",
        )]);
        assert!(has(&l, "a.F", "a.A.Next", Confidence::Certain));
        assert!(has(&l, "a.F", "a.B.End", Confidence::Probable));
    }

    #[test]
    fn plain_function_call_in_same_package() {
        let l = links(&[
            ("a/a.go", "package a\nfunc F() { helper() }\n"),
            ("a/b.go", "package a\nfunc helper() {}\n"),
        ]);
        assert!(has(&l, "a.F", "a.helper", Confidence::Certain));
    }

    #[test]
    fn local_shadows_package_qualifier() {
        let l = links(&[
            (
                "a/a.go",
                "package a\nimport \"example.com/shop/store\"\ntype T struct{}\nfunc (t T) Open() {}\nfunc F() { store := &T{}; store.Open() }\n",
            ),
            ("store/s.go", "package store\nfunc Open() {}\n"),
        ]);
        assert!(has(&l, "a.F", "a.T.Open", Confidence::Certain));
        assert!(!l.iter().any(|x| x.1 == "store.Open"));
    }
}
