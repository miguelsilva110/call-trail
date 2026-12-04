pub mod entry;
pub mod index;
pub mod parse;
pub mod resolve;

use rayon::prelude::*;

use crate::model::{LineRange, MethodInfo};
use crate::module::{LanguageModule, ModuleGraph};
use index::Index;
use parse::{JavaFile, JavaMethod, TypeDecl, method_id, parse_java};
use resolve::{Resolver, TypeTrackingResolver};

const TEST_ANNOTATIONS: [&str; 4] = ["Test", "ParameterizedTest", "RepeatedTest", "TestFactory"];

pub struct JavaModule {
    resolver: Box<dyn Resolver>,
}

impl JavaModule {
    pub fn new() -> Self {
        JavaModule {
            resolver: Box::new(TypeTrackingResolver),
        }
    }
}

impl Default for JavaModule {
    fn default() -> Self {
        Self::new()
    }
}

fn method_info(file: &JavaFile, t: &TypeDecl, m: &JavaMethod) -> MethodInfo {
    let is_test = file.path.contains("src/test/")
        || m.annotations
            .iter()
            .any(|a| TEST_ANNOTATIONS.contains(&a.name.as_str()));
    let display = if m.name == "<init>" {
        format!("new {}", t.simple)
    } else {
        format!("{}.{}", t.simple, m.name)
    };
    MethodInfo {
        id: method_id(&t.fqcn, m),
        display,
        path: file.path.clone(),
        range: LineRange {
            start: m.range.start,
            end: m.range.end,
        },
        is_test,
    }
}

fn file_methods(file: &JavaFile) -> Vec<MethodInfo> {
    file.types
        .iter()
        .flat_map(|t| t.methods.iter().map(move |m| method_info(file, t, m)))
        .collect()
}

impl LanguageModule for JavaModule {
    fn handles(&self, path: &str) -> bool {
        path.ends_with(".java")
    }

    fn outline(&self, path: &str, text: &str) -> Vec<MethodInfo> {
        file_methods(&parse_java(path, text))
    }

    fn graph(&self, files: &[(String, String)]) -> ModuleGraph {
        let parsed: Vec<JavaFile> = files
            .par_iter()
            .map(|(path, text)| parse_java(path, text))
            .collect();
        let index = Index::build(&parsed);
        ModuleGraph {
            methods: parsed.iter().flat_map(file_methods).collect(),
            links: self.resolver.resolve(&parsed, &index),
            entry_points: entry::entry_points(&parsed),
            ..ModuleGraph::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outline_ids_and_test_flag() {
        let m = JavaModule::new();
        let main = m.outline(
            "src/main/java/com/acme/A.java",
            "package com.acme;\nclass A { void ok() {} }\n",
        );
        assert_eq!(main.len(), 1);
        assert_eq!(main[0].id, "com.acme.A#ok()");
        assert_eq!(main[0].display, "A.ok");
        assert!(!main[0].is_test);

        let test = m.outline(
            "src/test/java/com/acme/ATest.java",
            "package com.acme;\nclass ATest { @Test void t() {} }\n",
        );
        assert_eq!(test.len(), 1);
        assert!(test[0].is_test);

        let annotated = m.outline(
            "src/main/java/com/acme/B.java",
            "package com.acme;\nclass B { @Test void t() {} }\n",
        );
        assert!(annotated[0].is_test);
    }

    #[test]
    fn constructor_display() {
        let m = JavaModule::new();
        let out = m.outline("A.java", "class A { A() {} }");
        assert_eq!(out[0].display, "new A");
    }

    #[test]
    fn handles_only_java() {
        let m = JavaModule::new();
        assert!(m.handles("a/B.java"));
        assert!(!m.handles("a/B.go"));
    }

    #[test]
    fn graph_lists_methods_of_all_files() {
        let files = vec![
            ("A.java".to_string(), "class A { void a() {} }".to_string()),
            ("B.java".to_string(), "class B { void b() {} }".to_string()),
        ];
        let g = JavaModule::new().graph(&files);
        assert_eq!(g.methods.len(), 2);
    }
}
