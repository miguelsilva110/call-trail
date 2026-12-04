//! The UI's TypeScript types are written by hand. This test keeps one sample of the JSON the
//! backend sends in `ui/src/lib/sample-open-mr.json`; a Vitest test checks the UI against it.
//! After changing a serialized type, run with `UPDATE_SAMPLE=1` and update the TS types.

use std::collections::BTreeMap;
use std::path::Path;

use analysis::source::MemorySource;
use analysis::{AnalysisInput, analyze, default_modules};
use review::app::OpenMr;
use review::host::{DiffRefs, LineSide, MrMeta, MrRef};
use review::progress::{change_order, progress};
use review::service::{ChangedFile, MrView};
use review::store::{CommentKind, NewComment, PendingComment};

fn sample() -> OpenMr {
    let svc_base = "package p;\nclass S {\n  void go() { x(); }\n  void x() {}\n}\n";
    let svc_head = "package p;\nclass S {\n  void go() { x(); y(); }\n  void x() {}\n}\n";
    let ctl = "package p;\n@RestController\nclass C {\n  S s;\n  @GetMapping(\"/a\")\n  void a() { s.go(); }\n}\n";
    let files = |svc: &str| -> BTreeMap<String, String> {
        BTreeMap::from([
            ("C.java".to_string(), ctl.to_string()),
            ("S.java".to_string(), svc.to_string()),
        ])
    };
    let mut src = MemorySource::default();
    src.commits.insert("base".into(), files(svc_base));
    src.commits.insert("head".into(), files(svc_head));
    let diff = "diff --git a/S.java b/S.java\n--- a/S.java\n+++ b/S.java\n@@ -3,1 +3,1 @@\n-  void go() { x(); }\n+  void go() { x(); y(); }\n";
    let analysis = analyze(
        &AnalysisInput {
            base: "base".into(),
            head: "head".into(),
            diff: diff.into(),
        },
        &src,
        &default_modules(),
    )
    .unwrap();
    let order = change_order(&analysis);
    let first = order[0].clone();
    OpenMr {
        progress: progress(&order, &Default::default()),
        reviewed: vec![],
        comments: vec![PendingComment {
            id: 1,
            comment: NewComment {
                kind: CommentKind::Line,
                body: "why y()?".into(),
                change_id: Some(first),
                old_path: Some("S.java".into()),
                new_path: Some("S.java".into()),
                side: Some(LineSide::New),
                line: Some(3),
            },
        }],
        order,
        view: MrView {
            mr: MrRef {
                host_url: "https://gitlab.example.com".into(),
                project_path: "team/shop".into(),
                iid: 482,
            },
            meta: MrMeta {
                title: "Publish OrderCreated".into(),
                author: "ana".into(),
                source_branch: "feat/x".into(),
                target_branch: "main".into(),
                web_url: "https://gitlab.example.com/team/shop/-/merge_requests/482".into(),
                project_id: 7,
                clone_url: "https://gitlab.example.com/team/shop.git".into(),
                diff_refs: DiffRefs {
                    base_sha: "base".into(),
                    start_sha: "base".into(),
                    head_sha: "head".into(),
                },
            },
            analysis,
            files: vec![ChangedFile {
                path: "S.java".into(),
                old_path: None,
                status: "modified".into(),
            }],
        },
    }
}

#[test]
fn serialized_open_mr_matches_the_sample_the_ui_tests_use() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ui/src/lib/sample-open-mr.json");
    let json = serde_json::to_string_pretty(&sample()).unwrap() + "\n";
    if std::env::var_os("UPDATE_SAMPLE").is_some() || !path.exists() {
        std::fs::write(&path, &json).unwrap();
    }
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        json,
        "backend JSON changed: rerun with UPDATE_SAMPLE=1 and update ui/src/lib/types.ts"
    );
}
