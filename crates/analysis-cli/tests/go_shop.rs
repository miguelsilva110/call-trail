mod common;

use std::process::Command;

use analysis::model::{AnalysisResult, ChangeKind, ChangeStatus, Confidence};
use common::fixture_repo;

fn analyse() -> AnalysisResult {
    let (tmp, base, head) = fixture_repo("go-shop");
    let out = Command::new(env!("CARGO_BIN_EXE_call-trail-analyze"))
        .arg("--repo")
        .arg(tmp.path())
        .args(["--base", &base, "--head", &head])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn go_shop_changes() {
    let r = analyse();
    let mut m: Vec<(&str, &ChangeStatus)> = r
        .changes
        .iter()
        .filter_map(|c| match &c.kind {
            ChangeKind::Method { method, status, .. } => Some((method.as_str(), status)),
            _ => None,
        })
        .collect();
    m.sort_by_key(|(id, _)| *id);
    assert_eq!(
        m,
        [
            ("internal/orders.Service.Create", &ChangeStatus::Modified),
            ("internal/store.Pg.Save", &ChangeStatus::Modified),
        ]
    );
    assert_eq!(r.changes.len(), 2, "{:#?}", r.changes);
}

#[test]
fn go_shop_flows_and_links() {
    let r = analyse();
    let titles: Vec<&str> = r.flows.iter().map(|f| f.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "POST /orders",
            "Mutation.createOrder",
            "Kafka orders.created"
        ]
    );

    let post = &r.flows[0];
    let create = r
        .changes
        .iter()
        .find(|c| matches!(&c.kind, ChangeKind::Method { method, .. } if method == "internal/orders.Service.Create"))
        .unwrap();
    let path = post.paths.iter().find(|p| p.change == create.id).unwrap();
    let chain: Vec<&str> = path.chain.iter().map(|s| s.method.as_str()).collect();
    assert_eq!(
        chain,
        ["cmd/api.handlers.create", "internal/orders.Service.Create"]
    );

    let save = r
        .links
        .iter()
        .find(|l| l.from == "internal/orders.Service.Create" && l.to == "internal/store.Pg.Save")
        .expect("interface call links to its only implementation");
    assert_eq!(save.confidence, Confidence::Certain);
}
