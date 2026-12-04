pub mod changes;
pub mod diff;
pub mod error;
pub mod flows;
pub mod go;
pub mod hash;
pub mod java;
pub mod model;
pub mod module;
pub mod source;

use std::collections::{BTreeMap, HashMap};

use changes::{FileSides, changes_for_file};
use diff::parse_unified;
use flows::build_flows;
use go::GoModule;
use java::JavaModule;
use model::{AnalysisResult, ChangeKind, ChangeStatus, MethodInfo};
use module::LanguageModule;
use source::Source;

pub use error::AnalysisError;

pub struct AnalysisInput {
    pub base: String,
    pub head: String,
    /// Unified diff text from base to head.
    pub diff: String,
}

pub fn default_modules() -> Vec<Box<dyn LanguageModule>> {
    vec![Box::new(JavaModule::new()), Box::new(GoModule::new())]
}

pub fn analyze(
    input: &AnalysisInput,
    source: &dyn Source,
    modules: &[Box<dyn LanguageModule>],
) -> Result<AnalysisResult, AnalysisError> {
    let diffs = parse_unified(&input.diff)?;
    let module_for = |path: &str| modules.iter().find(|m| m.handles(path));

    let head_paths = source.list_files(&input.head)?;
    let mut methods: BTreeMap<String, MethodInfo> = BTreeMap::new();
    let mut links = Vec::new();
    let mut entries = Vec::new();
    let mut head_text: HashMap<String, String> = HashMap::new();
    for module in modules {
        let paths: Vec<String> = head_paths
            .iter()
            .filter(|p| module.handles(p))
            .cloned()
            .collect();
        let texts = source.read_files(&input.head, &paths)?;
        let files: Vec<(String, String)> = paths
            .into_iter()
            .zip(texts)
            .filter_map(|(p, t)| t.map(|t| (p, t)))
            .collect();
        let graph = module.graph(&files);
        for m in graph.methods {
            methods.insert(m.id.clone(), m);
        }
        links.extend(graph.links);
        entries.extend(graph.entry_points);
        head_text.extend(files);
    }

    let base_paths: Vec<String> = diffs
        .iter()
        .filter_map(|d| d.old_path.as_deref())
        .filter(|p| module_for(p).is_some())
        .map(str::to_string)
        .collect();
    let base_texts = source.read_files(&input.base, &base_paths)?;
    let base_text: HashMap<String, String> = base_paths
        .into_iter()
        .zip(base_texts)
        .filter_map(|(p, t)| t.map(|t| (p, t)))
        .collect();

    let mut changes = Vec::new();
    for d in &diffs {
        let module = module_for(d.path());
        let base = d
            .old_path
            .as_deref()
            .and_then(|p| base_text.get(p).map(|t| (p, t.as_str())));
        let head = d
            .new_path
            .as_deref()
            .and_then(|p| head_text.get(p).map(|t| (p, t.as_str())));
        let outline = |side: Option<(&str, &str)>| match (module, side) {
            (Some(m), Some((path, text))) => m.outline(path, text),
            _ => Vec::new(),
        };
        let base_methods = outline(base);
        let head_methods = outline(head);
        let sides = FileSides {
            base_text: base.map(|b| b.1),
            head_text: head.map(|h| h.1),
            base_methods: &base_methods,
            head_methods: &head_methods,
        };
        let file_changes = changes_for_file(d, &sides);
        for c in &file_changes {
            if let ChangeKind::Method {
                method,
                status: ChangeStatus::Deleted,
                ..
            } = &c.kind
                && !methods.contains_key(method)
                && let Some(info) = base_methods.iter().find(|m| &m.id == method)
            {
                methods.insert(method.clone(), info.clone());
            }
        }
        changes.extend(file_changes);
    }

    let flows = build_flows(&changes, &methods, &links, &entries);
    Ok(AnalysisResult {
        base: input.base.clone(),
        head: input.head.clone(),
        methods,
        changes,
        links,
        flows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use source::MemorySource;

    fn src(files: &[(&str, &str)]) -> BTreeMap<String, String> {
        files
            .iter()
            .map(|(p, t)| (p.to_string(), t.to_string()))
            .collect()
    }

    #[test]
    fn analyze_in_memory() {
        let ctl_base = "package p;
@RestController
class C {
  S s;
  @GetMapping(\"/a\")\n  void a() { s.go(); }\n}\n";
        let ctl_head = ctl_base;
        let svc_base = "package p;\nclass S {\n  void go() { x(); }\n  void x() {}\n}\n";
        let svc_head = "package p;\nclass S {\n  void go() { x(); y(); }\n  void x() {}\n}\n";
        let mut s = MemorySource::default();
        s.commits.insert(
            "base".into(),
            src(&[("C.java", ctl_base), ("S.java", svc_base)]),
        );
        s.commits.insert(
            "head".into(),
            src(&[("C.java", ctl_head), ("S.java", svc_head)]),
        );
        let diff = "diff --git a/S.java b/S.java\n--- a/S.java\n+++ b/S.java\n@@ -3,1 +3,1 @@\n-  void go() { x(); }\n+  void go() { x(); y(); }\n";
        let r = analyze(
            &AnalysisInput {
                base: "base".into(),
                head: "head".into(),
                diff: diff.into(),
            },
            &s,
            &default_modules(),
        )
        .unwrap();
        assert_eq!(r.changes.len(), 1);
        assert_eq!(r.flows.len(), 1);
        assert_eq!(r.flows[0].title, "GET /a");
        let chain: Vec<&str> = r.flows[0].paths[0]
            .chain
            .iter()
            .map(|s| s.method.as_str())
            .collect();
        assert_eq!(chain, ["p.C#a()", "p.S#go()"]);
    }

    #[test]
    fn mixed_java_and_go_changes_make_separate_flows() {
        let java = "package p;\n@RestController\nclass C {\n  @GetMapping(\"/a\")\n  void a() { int x = 1; }\n}\n";
        let java_head = java.replace("int x = 1;", "int x = 2;");
        let go = "package main\nimport \"net/http\"\nfunc h(w http.ResponseWriter, r *http.Request) {\n  x := 1\n  _ = x\n}\nfunc Setup() { http.HandleFunc(\"/g\", h) }\n";
        let go_head = go.replace("x := 1", "x := 2");
        let mut s = MemorySource::default();
        s.commits
            .insert("base".into(), src(&[("C.java", java), ("main.go", go)]));
        s.commits.insert(
            "head".into(),
            src(&[("C.java", &java_head), ("main.go", &go_head)]),
        );
        let diff = "diff --git a/C.java b/C.java\n--- a/C.java\n+++ b/C.java\n@@ -5,1 +5,1 @@\n-  void a() { int x = 1; }\n+  void a() { int x = 2; }\ndiff --git a/main.go b/main.go\n--- a/main.go\n+++ b/main.go\n@@ -4,1 +4,1 @@\n-  x := 1\n+  x := 2\n";
        let r = analyze(
            &AnalysisInput {
                base: "base".into(),
                head: "head".into(),
                diff: diff.into(),
            },
            &s,
            &default_modules(),
        )
        .unwrap();
        assert_eq!(r.changes.len(), 2);
        let titles: Vec<&str> = r.flows.iter().map(|f| f.title.as_str()).collect();
        assert_eq!(titles, ["GET /a", "ALL /g"]);
    }

    #[test]
    fn deleted_method_info_comes_from_base() {
        let base = "package p;\nclass S {\n  void gone() {}\n  void stay() {}\n}\n";
        let head = "package p;\nclass S {\n  void stay() {}\n}\n";
        let mut s = MemorySource::default();
        s.commits.insert("base".into(), src(&[("S.java", base)]));
        s.commits.insert("head".into(), src(&[("S.java", head)]));
        let diff = "diff --git a/S.java b/S.java\n--- a/S.java\n+++ b/S.java\n@@ -3,1 +2,0 @@\n-  void gone() {}\n";
        let r = analyze(
            &AnalysisInput {
                base: "base".into(),
                head: "head".into(),
                diff: diff.into(),
            },
            &s,
            &default_modules(),
        )
        .unwrap();
        assert!(r.methods.contains_key("p.S#gone()"));
        assert_eq!(r.flows[0].id, "root:p.S#gone()");
    }
}
