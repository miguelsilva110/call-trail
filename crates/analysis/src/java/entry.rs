use super::parse::{Annotation, JavaFile, JavaMethod, TypeDecl, method_id};
use crate::model::{EntryKind, EntryPoint};

pub fn entry_points(files: &[JavaFile]) -> Vec<EntryPoint> {
    let mut out = Vec::new();
    for file in files {
        if file.path.contains("src/test/") {
            continue;
        }
        for ty in &file.types {
            let controller = ty
                .annotations
                .iter()
                .any(|a| a.name == "RestController" || a.name == "Controller");
            let prefix = find(&ty.annotations, "RequestMapping")
                .and_then(|a| first_value(a, &["value", "path"]))
                .unwrap_or_default();
            for m in &ty.methods {
                if let Some((kind, title)) = classify(ty, m, controller, &prefix) {
                    out.push(EntryPoint {
                        method: method_id(&ty.fqcn, m),
                        kind,
                        title,
                    });
                }
            }
        }
    }
    out
}

fn find<'a>(annotations: &'a [Annotation], name: &str) -> Option<&'a Annotation> {
    annotations.iter().find(|a| a.name == name)
}

fn values(a: &Annotation, keys: &[&str]) -> Vec<String> {
    keys.iter()
        .find_map(|k| a.args.iter().find(|(name, _)| name == k))
        .map(|(_, v)| v.clone())
        .unwrap_or_default()
}

fn first_value(a: &Annotation, keys: &[&str]) -> Option<String> {
    values(a, keys).into_iter().next()
}

fn classify(
    ty: &TypeDecl,
    m: &JavaMethod,
    controller: bool,
    class_path: &str,
) -> Option<(EntryKind, String)> {
    if controller {
        for a in &m.annotations {
            let verb = match a.name.as_str() {
                "GetMapping" => "GET".to_string(),
                "PostMapping" => "POST".to_string(),
                "PutMapping" => "PUT".to_string(),
                "DeleteMapping" => "DELETE".to_string(),
                "PatchMapping" => "PATCH".to_string(),
                "RequestMapping" => first_value(a, &["method"])
                    .map(|v| v.rsplit('.').next().unwrap_or(&v).to_string())
                    .unwrap_or_else(|| "ALL".to_string()),
                _ => continue,
            };
            let own = first_value(a, &["value", "path"]).unwrap_or_default();
            let path = join_path(class_path, &own);
            let title = format!("{verb} {path}");
            return Some((EntryKind::Http { verb, path }, title));
        }
    }
    if let Some(a) = find(&m.annotations, "KafkaListener") {
        let topics = values(a, &["topics"]);
        let title = format!("@KafkaListener {}", topics.join(", "))
            .trim_end()
            .to_string();
        return Some((EntryKind::Kafka { topics }, title));
    }
    if let Some(a) = find(&m.annotations, "RabbitListener") {
        let queues = values(a, &["queues"]);
        let title = format!("@RabbitListener {}", queues.join(", "))
            .trim_end()
            .to_string();
        return Some((EntryKind::Rabbit { queues }, title));
    }
    if let Some(a) = find(&m.annotations, "EventListener") {
        let event_type = m
            .params
            .first()
            .map(|p| p.type_name.clone())
            .or_else(|| first_value(a, &["classes", "value"]))
            .map(|t| t.rsplit('.').next().unwrap_or(&t).to_string())
            .unwrap_or_default();
        let title = format!("@EventListener {event_type}")
            .trim_end()
            .to_string();
        return Some((EntryKind::Event { event_type }, title));
    }
    if find(&m.annotations, "Scheduled").is_some() {
        return Some((
            EntryKind::Scheduled,
            format!("@Scheduled {}.{}", ty.simple, m.name),
        ));
    }
    None
}

fn join_path(prefix: &str, path: &str) -> String {
    let parts: Vec<&str> = [prefix, path]
        .iter()
        .map(|p| p.trim_matches('/'))
        .filter(|p| !p.is_empty())
        .collect();
    format!("/{}", parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::java::parse::parse_java;

    fn entries(src: &str) -> Vec<EntryPoint> {
        entries_at("src/main/java/A.java", src)
    }

    fn entries_at(path: &str, src: &str) -> Vec<EntryPoint> {
        entry_points(&[parse_java(path, src)])
    }

    fn http(verb: &str, path: &str) -> EntryKind {
        EntryKind::Http {
            verb: verb.into(),
            path: path.into(),
        }
    }

    #[test]
    fn post_mapping_with_class_prefix() {
        let e = entries(
            "package p; @RestController @RequestMapping(\"/orders\") class C { @PostMapping Object create() { return null; } }",
        );
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].kind, http("POST", "/orders"));
        assert_eq!(e[0].title, "POST /orders");
        assert_eq!(e[0].method, "p.C#create()");
    }

    #[test]
    fn path_joining() {
        let e = entries(
            "@RestController @RequestMapping(\"/orders/\") class C { @GetMapping(\"/{id}\") void a() {} }\n@RestController class D { @GetMapping(\"items\") void b() {} }",
        );
        assert_eq!(e[0].kind, http("GET", "/orders/{id}"));
        assert_eq!(e[1].kind, http("GET", "/items"));
    }

    #[test]
    fn request_mapping_verbs() {
        let e = entries(
            "@RestController class C { @RequestMapping(value = \"/x\", method = RequestMethod.PUT) void a() {} @RequestMapping(\"/x\") void b() {} @DeleteMapping(path = \"/y\") void c() {} }",
        );
        assert_eq!(e[0].kind, http("PUT", "/x"));
        assert_eq!(e[1].title, "ALL /x");
        assert_eq!(e[2].kind, http("DELETE", "/y"));
    }

    #[test]
    fn controller_annotation_works() {
        let e =
            entries("@Controller class C { @GetMapping(\"/a\") String page() { return \"\"; } }");
        assert_eq!(e.len(), 1);
    }

    #[test]
    fn mapping_without_controller_ignored() {
        assert!(entries("class C { @GetMapping(\"/a\") void a() {} }").is_empty());
    }

    #[test]
    fn controller_method_without_mapping_ignored() {
        assert!(entries("@RestController class C { void helper() {} }").is_empty());
    }

    #[test]
    fn constant_path_kept_as_text() {
        let e = entries("@RestController class C { @GetMapping(ApiPaths.ORDERS) void a() {} }");
        assert_eq!(e[0].kind, http("GET", "/ApiPaths.ORDERS"));
    }

    #[test]
    fn listeners_and_scheduled() {
        let e = entries(
            "class BulkImportJob {\n @KafkaListener(topics = {\"a\", \"b\"}) void k() {}\n @RabbitListener(queues = \"q\") void r() {}\n @EventListener void on(OrderCreated e) {}\n @Scheduled(cron = \"0 0 * * * *\") void run() {}\n}",
        );
        assert_eq!(e.len(), 4);
        assert_eq!(
            e[0].kind,
            EntryKind::Kafka {
                topics: vec!["a".into(), "b".into()]
            }
        );
        assert_eq!(e[0].title, "@KafkaListener a, b");
        assert_eq!(e[1].title, "@RabbitListener q");
        assert_eq!(
            e[2].kind,
            EntryKind::Event {
                event_type: "OrderCreated".into()
            }
        );
        assert_eq!(e[2].title, "@EventListener OrderCreated");
        assert_eq!(e[3].kind, EntryKind::Scheduled);
        assert_eq!(e[3].title, "@Scheduled BulkImportJob.run");
    }

    #[test]
    fn fully_qualified_annotation() {
        let e = entries(
            "class C { @org.springframework.kafka.annotation.KafkaListener(topics = \"x\") void k() {} }",
        );
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].title, "@KafkaListener x");
    }

    #[test]
    fn test_files_never_entry_points() {
        let src = "@RestController class C { @GetMapping(\"/a\") void a() {} }";
        assert!(entries_at("src/test/java/C.java", src).is_empty());
    }
}
