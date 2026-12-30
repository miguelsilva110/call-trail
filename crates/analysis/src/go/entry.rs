use std::collections::{HashMap, HashSet};

use crate::model::{EntryKind, EntryPoint};

use super::index::{GoIndex, real_dir};
use super::parse::{GoArg, GoCall, GoFile, GoFunc, GoRecv, func_id};
use super::resolve::{call_targets, has_var, path_ty};

const MAX_WRAP: usize = 8;

pub fn go_entry_points(files: &[GoFile], ix: &GoIndex) -> Vec<EntryPoint> {
    let mut consts: HashMap<String, HashMap<&str, &str>> = HashMap::new();
    for f in files {
        let m = consts.entry(real_dir(f)).or_default();
        for (k, v) in &f.consts {
            m.insert(k, v);
        }
    }
    let mut out: Vec<EntryPoint> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut push = |out: &mut Vec<EntryPoint>, method: String, kind: EntryKind, title: String| {
        if seen.insert(method.clone()) {
            out.push(EntryPoint {
                method,
                kind,
                title,
            });
        }
    };

    for f in files.iter().filter(|f| !f.is_test) {
        let dir_consts = consts.get(&real_dir(f));
        for fun in &f.funcs {
            let id = func_id(f, fun);
            for c in &fun.calls {
                if let Some((handler, kind, title)) = http_registration(ix, f, fun, &id, c) {
                    push(&mut out, handler, kind, title);
                }
            }
            if let Some((kind, title)) = graphql(f, fun) {
                push(&mut out, id.clone(), kind, title);
            }
            for (method, kind, title) in kafka(ix, f, fun, &id, dir_consts) {
                push(&mut out, method, kind, title);
            }
        }
    }
    for f in files.iter().filter(|f| !f.is_test) {
        for fun in &f.funcs {
            if fun.name == "ServeHTTP"
                && let Some(r) = &fun.recv
            {
                push(
                    &mut out,
                    func_id(f, fun),
                    EntryKind::Http {
                        verb: "ALL".into(),
                        path: String::new(),
                    },
                    format!("ServeHTTP {}", r.ty),
                );
            }
        }
    }
    out
}

/// True when `recv` is a variable or field whose written type is `ty`, or a local made by `ctor`.
fn recv_is(
    ix: &GoIndex,
    file: &GoFile,
    fun: &GoFunc,
    recv: &GoRecv,
    ty: &str,
    ctor: (&str, &str),
) -> bool {
    match recv {
        GoRecv::Ident(x) => {
            if let Some(l) = fun.locals.iter().rev().find(|l| &l.name == x) {
                return l.ty == ty
                    || l.from_call
                        .as_ref()
                        .is_some_and(|(q, n)| q.as_deref() == Some(ctor.0) && n == ctor.1);
            }
            fun.params.iter().any(|p| &p.name == x && p.ty == ty)
        }
        GoRecv::Selector(path) if path.len() >= 2 => {
            let (field, prefix) = match path.split_last() {
                Some(x) => x,
                None => return false,
            };
            path_ty(ix, file, fun, prefix)
                .and_then(|t| ix.raw_field_ty(&t, field))
                .is_some_and(|t| t == ty)
        }
        _ => false,
    }
}

fn http_registration(
    ix: &GoIndex,
    file: &GoFile,
    fun: &GoFunc,
    enclosing: &str,
    c: &GoCall,
) -> Option<(String, EntryKind, String)> {
    if !matches!(c.name.as_str(), "HandleFunc" | "Handle") || c.args.len() < 2 {
        return None;
    }
    let on_default_mux = matches!(&c.receiver, GoRecv::Ident(x)
        if x == "http" && !has_var(fun, x) && file.imports.iter().any(|i| i.path == "net/http"));
    if !on_default_mux
        && !recv_is(
            ix,
            file,
            fun,
            &c.receiver,
            "http.ServeMux",
            ("http", "NewServeMux"),
        )
    {
        return None;
    }
    let GoArg::String(pattern) = &c.args[0] else {
        return None;
    };
    let handler = handler_id(ix, file, fun, enclosing, &c.args[1], 0)?;
    let (verb, path) = split_pattern(pattern);
    let title = format!("{verb} {path}");
    Some((handler, EntryKind::Http { verb, path }, title))
}

/// `GET /orders/{id}` splits into verb and path; a pattern with no method means every verb.
fn split_pattern(p: &str) -> (String, String) {
    match p.split_once(' ') {
        Some((verb, rest)) if !verb.is_empty() && verb.chars().all(|c| c.is_ascii_uppercase()) => {
            (verb.to_string(), rest.trim().to_string())
        }
        _ => ("ALL".to_string(), p.to_string()),
    }
}

fn handler_id(
    ix: &GoIndex,
    file: &GoFile,
    fun: &GoFunc,
    enclosing: &str,
    arg: &GoArg,
    depth: usize,
) -> Option<String> {
    if depth > MAX_WRAP {
        return None;
    }
    match arg {
        GoArg::Ident(h) => ix.func(&real_dir(file), h).map(|t| t.id.clone()),
        GoArg::Selector(path, name) => {
            let t = path_ty(ix, file, fun, path)?;
            ix.method(&t, name).map(|m| m.id.clone())
        }
        // a closure's calls belong to the function that creates it
        GoArg::FuncLit => Some(enclosing.to_string()),
        GoArg::Call(c) => c
            .args
            .iter()
            .find_map(|a| handler_id(ix, file, fun, enclosing, a, depth + 1)),
        _ => None,
    }
}

fn graphql(file: &GoFile, fun: &GoFunc) -> Option<(EntryKind, String)> {
    if !file.path.ends_with(".resolvers.go") {
        return None;
    }
    let recv = fun.recv.as_ref()?;
    let base = recv.ty.strip_suffix("Resolver")?;
    let mut chars = base.chars();
    let first = chars.next()?;
    if !first.is_lowercase() {
        return None;
    }
    let ty: String = first.to_uppercase().chain(chars).collect();
    let mut name = fun.name.chars();
    let op_first = name.next()?;
    let operation = format!(
        "{ty}.{}",
        op_first.to_lowercase().chain(name).collect::<String>()
    );
    Some((
        EntryKind::Graphql {
            operation: operation.clone(),
        },
        operation,
    ))
}

fn topic_of(arg: &GoArg, consts: Option<&HashMap<&str, &str>>) -> Vec<String> {
    match arg {
        GoArg::String(s) => vec![s.clone()],
        GoArg::Strings(v) => v.clone(),
        GoArg::Ident(n) => consts
            .and_then(|c| c.get(n.as_str()))
            .map(|v| vec![v.to_string()])
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn kafka(
    ix: &GoIndex,
    file: &GoFile,
    fun: &GoFunc,
    id: &str,
    consts: Option<&HashMap<&str, &str>>,
) -> Vec<(String, EntryKind, String)> {
    let reads = |c: &&GoCall| {
        matches!(c.name.as_str(), "ReadMessage" | "Poll")
            && recv_is(
                ix,
                file,
                fun,
                &c.receiver,
                "kafka.Consumer",
                ("kafka", "NewConsumer"),
            )
    };
    if !fun.calls.iter().any(|c| reads(&c)) {
        return Vec::new();
    }
    let mut topics: Vec<String> = Vec::new();
    for c in &fun.calls {
        if matches!(c.name.as_str(), "Subscribe" | "SubscribeTopics")
            && let Some(a) = c.args.first()
        {
            topics.extend(topic_of(a, consts));
        }
    }
    let title = if topics.is_empty() {
        format!("Kafka consumer {}", fun.name)
    } else {
        format!("Kafka {}", topics.join(", "))
    };
    let kind = EntryKind::Kafka {
        topics: topics.clone(),
    };
    // when the loop passes each message to a function that resolves, that function is the
    // entry point, so the loop and its handler do not make two identical flows
    let mut out = Vec::new();
    let msg_vars: Vec<&str> = fun
        .locals
        .iter()
        .filter(|l| {
            l.from_call
                .as_ref()
                .is_some_and(|(_, n)| matches!(n.as_str(), "ReadMessage" | "Poll"))
        })
        .map(|l| l.name.as_str())
        .collect();
    for c in &fun.calls {
        let passes = c
            .args
            .iter()
            .any(|a| matches!(a, GoArg::Ident(n) if msg_vars.contains(&n.as_str())));
        if passes {
            for t in call_targets(ix, file, fun, c) {
                out.push((t.id, kind.clone(), title.clone()));
            }
        }
    }
    if out.is_empty() {
        out.push((id.to_string(), kind, title));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::go::parse::parse_go;

    fn entries(files: &[(&str, &str)]) -> Vec<EntryPoint> {
        let parsed: Vec<GoFile> = files.iter().map(|(p, t)| parse_go(p, t)).collect();
        let ix = GoIndex::build(&parsed, Some("example.com/shop"));
        go_entry_points(&parsed, &ix)
    }

    fn titles(e: &[EntryPoint]) -> Vec<(&str, &str)> {
        e.iter()
            .map(|x| (x.method.as_str(), x.title.as_str()))
            .collect()
    }

    #[test]
    fn http_handlefunc_with_method_value() {
        let e = entries(&[(
            "a/a.go",
            "package a\nimport \"net/http\"\ntype S struct{}\nfunc (s *S) list(w http.ResponseWriter, r *http.Request) {}\nfunc Setup(s *S) { http.HandleFunc(\"/orders\", s.list) }\n",
        )]);
        assert_eq!(titles(&e), [("a.S.list", "ALL /orders")]);
    }

    #[test]
    fn http_mux_field_handle_with_pattern_verb() {
        let e = entries(&[(
            "a/a.go",
            "package a\nimport \"net/http\"\ntype S struct{ mux *http.ServeMux }\nfunc (s *S) get(w http.ResponseWriter, r *http.Request) {}\nfunc (s *S) routes() { s.mux.HandleFunc(\"GET /orders/{id}\", s.get) }\n",
        )]);
        assert_eq!(titles(&e), [("a.S.get", "GET /orders/{id}")]);
        assert_eq!(
            e[0].kind,
            EntryKind::Http {
                verb: "GET".into(),
                path: "/orders/{id}".into()
            }
        );
    }

    #[test]
    fn http_local_mux_and_middleware_wrapped_handler() {
        let e = entries(&[(
            "a/a.go",
            "package a\nimport \"net/http\"\nfunc h(w http.ResponseWriter, r *http.Request) {}\nfunc logging(n http.Handler) http.Handler { return n }\nfunc Setup() {\n  mux := http.NewServeMux()\n  mux.Handle(\"POST /x\", logging(http.HandlerFunc(h)))\n}\n",
        )]);
        assert_eq!(titles(&e), [("a.h", "POST /x")]);
    }

    #[test]
    fn func_literal_handler_uses_enclosing_function() {
        let e = entries(&[(
            "a/a.go",
            "package a\nimport \"net/http\"\nfunc Setup() { http.HandleFunc(\"/y\", func(w http.ResponseWriter, r *http.Request) {}) }\n",
        )]);
        assert_eq!(titles(&e), [("a.Setup", "ALL /y")]);
    }

    #[test]
    fn servehttp_method_is_entry() {
        let e = entries(&[(
            "a/a.go",
            "package a\nimport \"net/http\"\ntype H struct{}\nfunc (h H) ServeHTTP(w http.ResponseWriter, r *http.Request) {}\n",
        )]);
        assert_eq!(titles(&e), [("a.H.ServeHTTP", "ServeHTTP H")]);
    }

    #[test]
    fn non_http_handlefunc_ignored() {
        let e = entries(&[(
            "a/a.go",
            "package a\ntype R struct{}\nfunc (r R) HandleFunc(p string, f func()) {}\nfunc Setup(r R) { r.HandleFunc(\"/z\", Setup2) }\nfunc Setup2() {}\n",
        )]);
        assert!(e.is_empty());
    }

    #[test]
    fn gqlgen_resolver_titles() {
        let e = entries(&[(
            "graph/schema.resolvers.go",
            "package graph\nfunc (r *mutationResolver) CreateOrder() {}\nfunc (r *queryResolver) Order() {}\nfunc (r *orderResolver) Items() {}\nfunc (r *Resolver) Mutation() {}\n",
        )]);
        let t: Vec<&str> = e.iter().map(|x| x.title.as_str()).collect();
        assert_eq!(t, ["Mutation.createOrder", "Query.order", "Order.items"]);
    }

    #[test]
    fn kafka_readmessage_loop_with_subscribe_topic() {
        let e = entries(&[(
            "c/c.go",
            "package c\nimport \"github.com/confluentinc/confluent-kafka-go/v2/kafka\"\nconst topic = \"orders\"\nfunc Run() {\n  c, _ := kafka.NewConsumer(nil)\n  c.SubscribeTopics([]string{topic2()}, nil)\n  c.Subscribe(topic, nil)\n  for {\n    msg, err := c.ReadMessage(-1)\n    _ = err\n    _ = msg\n  }\n}\n",
        )]);
        assert_eq!(titles(&e), [("c.Run", "Kafka orders")]);
    }

    #[test]
    fn kafka_handler_called_from_loop_is_entry() {
        let e = entries(&[(
            "c/c.go",
            "package c\nimport \"github.com/confluentinc/confluent-kafka-go/v2/kafka\"\ntype H struct{}\nfunc (h *H) handle(m *kafka.Message) {}\nfunc Run(h *H, c *kafka.Consumer) {\n  c.SubscribeTopics([]string{\"a\", \"b\"}, nil)\n  for {\n    msg, _ := c.ReadMessage(-1)\n    h.handle(msg)\n  }\n}\n",
        )]);
        let m: Vec<&str> = e.iter().map(|x| x.method.as_str()).collect();
        assert_eq!(m, ["c.H.handle"]);
        assert!(e.iter().all(|x| x.title == "Kafka a, b"));
    }

    #[test]
    fn kafka_unknown_topic_titles_by_function() {
        let e = entries(&[(
            "c/c.go",
            "package c\nimport \"github.com/confluentinc/confluent-kafka-go/v2/kafka\"\nfunc Run(c *kafka.Consumer) {\n  c.Poll(100)\n}\n",
        )]);
        assert_eq!(titles(&e), [("c.Run", "Kafka consumer Run")]);
    }

    #[test]
    fn test_files_are_not_entries() {
        let e = entries(&[(
            "a/a_test.go",
            "package a\nimport \"net/http\"\nfunc Setup() { http.HandleFunc(\"/y\", func(w http.ResponseWriter, r *http.Request) {}) }\n",
        )]);
        assert!(e.is_empty());
    }
}
