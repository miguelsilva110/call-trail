use std::collections::BTreeMap;
use std::time::Instant;

use analysis::source::MemorySource;
use analysis::{AnalysisInput, analyze, default_modules};

const CLASSES: usize = 3000;
const PACKAGES: usize = 30;

fn path(i: usize) -> String {
    format!("src/p{}/C{i}.java", i % PACKAGES)
}

fn class_text(i: usize, edited: bool) -> String {
    let next = (i + 1) % CLASSES;
    let mut s = format!(
        "package p{};\nimport p{}.C{next};\npublic class C{i} {{\n  private C{next} next;\n",
        i % PACKAGES,
        next % PACKAGES
    );
    for m in 0..5 {
        if edited && m == 2 {
            s.push_str("  public void m2() { next.m2(); next.m3(); }\n");
        } else {
            s.push_str(&format!("  public void m{m}() {{ next.m{m}(); }}\n"));
        }
    }
    s.push_str("}\n");
    s
}

#[test]
#[ignore]
fn perf_3000_files() {
    let files = |edited_class: Option<usize>| -> BTreeMap<String, String> {
        (0..CLASSES)
            .map(|i| (path(i), class_text(i, edited_class == Some(i))))
            .collect()
    };
    let mut source = MemorySource::default();
    source.commits.insert("base".into(), files(None));
    source.commits.insert("head".into(), files(Some(0)));
    // m2 is on line 7 of the class text
    let diff = format!(
        "diff --git a/{p} b/{p}\n--- a/{p}\n+++ b/{p}\n@@ -7,1 +7,1 @@\n-  public void m2() {{ next.m2(); }}\n+  public void m2() {{ next.m2(); next.m3(); }}\n",
        p = path(0)
    );
    let started = Instant::now();
    let result = analyze(
        &AnalysisInput {
            base: "base".into(),
            head: "head".into(),
            diff,
        },
        &source,
        &default_modules(),
    )
    .unwrap();
    let elapsed = started.elapsed();
    assert_eq!(result.changes.len(), 1);
    assert!(elapsed.as_secs_f64() < 3.0, "took {elapsed:?}");
}
