mod common;

use std::fs;
use std::process::Command;

use analysis::model::{
    AnalysisResult, Change, ChangeKind, ChangeStatus, Confidence, Flow, FlowKind, FlowPath,
};
use analysis::source::Source;
use analysis_cli::git::GitSource;
use common::{fixture_repo, git};

const CTL: &str = "com.acme.shop.order.OrderController";
const IMPL: &str = "com.acme.shop.order.OrderServiceImpl";
const VALIDATOR: &str = "com.acme.shop.order.OrderValidator";

fn run(repo: &std::path::Path, base: &str, head: &str) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_call-trail-analyze"))
        .args(["--repo"])
        .arg(repo)
        .args(["--base", base, "--head", head])
        .output()
        .unwrap()
}

fn analyse_shop() -> AnalysisResult {
    let (tmp, base, head) = fixture_repo("spring-shop");
    let out = run(tmp.path(), &base, &head);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn method_changes(r: &AnalysisResult) -> Vec<(&str, &ChangeStatus, bool)> {
    r.changes
        .iter()
        .filter_map(|c| match &c.kind {
            ChangeKind::Method {
                method,
                status,
                is_test,
                ..
            } => Some((method.as_str(), status, *is_test)),
            _ => None,
        })
        .collect()
}

fn hunk_paths(r: &AnalysisResult) -> Vec<&str> {
    r.changes
        .iter()
        .filter(|c| matches!(c.kind, ChangeKind::Hunk { .. }))
        .map(|c| c.path.as_str())
        .collect()
}

fn flow<'a>(r: &'a AnalysisResult, title: &str) -> &'a Flow {
    r.flows.iter().find(|f| f.title == title).unwrap()
}

fn path_for<'a>(r: &'a AnalysisResult, f: &'a Flow, method: &str) -> &'a FlowPath {
    let change: &Change = r
        .changes
        .iter()
        .find(|c| matches!(&c.kind, ChangeKind::Method { method: m, .. } if m == method))
        .unwrap();
    f.paths.iter().find(|p| p.change == change.id).unwrap()
}

fn display(r: &AnalysisResult, id: &str) -> String {
    r.methods[id].display.clone()
}

#[test]
fn spring_shop_changes() {
    let r = analyse_shop();
    assert_eq!(r.changes.len(), 9, "{:#?}", r.changes);
    let methods = method_changes(&r);
    let modified = |m: &str| {
        methods
            .iter()
            .any(|(id, s, t)| *id == m && **s == ChangeStatus::Modified && !*t)
    };
    assert!(modified(&format!("{IMPL}#create(CreateOrder)")));
    assert!(modified(&format!("{VALIDATOR}#validate(CreateOrder)")));
    assert!(modified(
        "com.acme.shop.payments.PaymentListener#onPayment(String)"
    ));
    assert!(modified("com.acme.shop.legacy.LegacyExporter#export()"));
    assert!(methods.iter().any(|(id, s, t)| {
        *id == "com.acme.shop.order.OrderServiceImplTest#createPublishesEvent()"
            && **s == ChangeStatus::Added
            && *t
    }));
    assert_eq!(methods.len(), 5);

    let mut hunks = hunk_paths(&r);
    hunks.sort();
    assert_eq!(
        hunks,
        [
            "src/main/java/com/acme/shop/events/OrderCreated.java",
            "src/main/java/com/acme/shop/order/Order.java",
            "src/main/java/com/acme/shop/order/OrderServiceImpl.java",
            "src/main/resources/application.yml",
        ]
    );
}

#[test]
fn spring_shop_flows() {
    let r = analyse_shop();
    let titles: Vec<&str> = r.flows.iter().map(|f| f.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "POST /orders",
            "@KafkaListener payments",
            "@Scheduled BulkImportJob.run",
            "LegacyExporter.export",
            "Tests",
            "Other changes"
        ]
    );
    assert_eq!(r.flows[3].kind, FlowKind::Orphan);

    let post = flow(&r, "POST /orders");
    let create = path_for(&r, post, &format!("{IMPL}#create(CreateOrder)"));
    let names: Vec<String> = create
        .chain
        .iter()
        .map(|s| display(&r, &s.method))
        .collect();
    assert_eq!(names, ["OrderController.create", "OrderServiceImpl.create"]);
    assert_eq!(create.chain[1].via, Some(Confidence::Certain));
    let callee = |id: &str| create.callees.iter().find(|s| s.method.ends_with(id));
    assert_eq!(
        callee("OrderValidator#validate(CreateOrder)").unwrap().via,
        Some(Confidence::Certain)
    );
    assert_eq!(
        callee("OrderRepository#save(Order)").unwrap().via,
        Some(Confidence::Certain)
    );
    assert_eq!(
        callee("KafkaEventPublisher#publish(Object)").unwrap().via,
        Some(Confidence::Probable)
    );
    assert_eq!(
        callee("LogEventPublisher#publish(Object)").unwrap().via,
        Some(Confidence::Probable)
    );
    assert_eq!(
        create.other_callers,
        ["com.acme.shop.jobs.BulkImportJob#run()"]
    );

    let validate = path_for(&r, post, &format!("{VALIDATOR}#validate(CreateOrder)"));
    let chain: Vec<&str> = validate.chain.iter().map(|s| s.method.as_str()).collect();
    assert_eq!(
        chain,
        [
            format!("{CTL}#create(CreateOrder)"),
            format!("{IMPL}#create(CreateOrder)"),
            format!("{VALIDATOR}#validate(CreateOrder)")
        ]
    );

    let kafka = flow(&r, "@KafkaListener payments");
    assert_eq!(kafka.paths.len(), 1);
    assert_eq!(kafka.paths[0].chain.len(), 1);
    assert_eq!(
        kafka.paths[0].chain[0].method,
        "com.acme.shop.payments.PaymentListener#onPayment(String)"
    );

    assert_eq!(flow(&r, "@Scheduled BulkImportJob.run").paths.len(), 2);

    let other = flow(&r, "Other changes");
    let paths: Vec<&str> = other
        .changes
        .iter()
        .map(|id| {
            r.changes
                .iter()
                .find(|c| &c.id == id)
                .unwrap()
                .path
                .as_str()
        })
        .collect();
    assert_eq!(
        paths,
        [
            "src/main/java/com/acme/shop/events/OrderCreated.java",
            "src/main/java/com/acme/shop/order/Order.java",
            "src/main/java/com/acme/shop/order/OrderServiceImpl.java",
            "src/main/resources/application.yml",
        ]
    );
}

#[test]
fn rejects_option_like_commit() {
    let (tmp, _, head) = fixture_repo("spring-shop");
    let out = run(tmp.path(), "-x", &head);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("-x"));
}

#[test]
fn git_source_reads_unusual_paths() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q"]);
    fs::create_dir_all(dir.join("docs")).unwrap();
    fs::create_dir_all(dir.join("a b")).unwrap();
    fs::write(dir.join("docs/notas pt é.md"), "olá\n").unwrap();
    fs::write(dir.join("docs/binary.bin"), [0xff, 0xfe, 0x00, 0x01]).unwrap();
    let body = "class Old {\n  void a() {}\n  void b() {}\n  void c() {}\n  void d() {}\n}\n";
    fs::write(dir.join("a b/Old.java"), body).unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", "one"]);
    let base = git(dir, &["rev-parse", "HEAD"]);
    fs::create_dir_all(dir.join("a b")).unwrap();
    git(dir, &["mv", "a b/Old.java", "a b/New.java"]);
    fs::write(
        dir.join("a b/New.java"),
        body.replace("void d() {}", "void d() { a(); }"),
    )
    .unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", "two"]);
    let head = git(dir, &["rev-parse", "HEAD"]);

    let source = GitSource::new(dir.to_path_buf());
    let got = source
        .read_files(
            &head,
            &[
                "docs/notas pt é.md".to_string(),
                "docs/binary.bin".to_string(),
                "missing.txt".to_string(),
            ],
        )
        .unwrap();
    assert_eq!(got, [Some("olá\n".to_string()), None, None]);
    let files = source.list_files(&head).unwrap();
    assert!(files.contains(&"docs/notas pt é.md".to_string()));

    let out = run(dir, &base, &head);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let r: AnalysisResult = serde_json::from_slice(&out.stdout).unwrap();
    let methods: Vec<_> = r
        .changes
        .iter()
        .filter(|c| matches!(c.kind, ChangeKind::Method { .. }))
        .collect();
    assert_eq!(methods.len(), 1, "{methods:?}");
    assert!(matches!(
        methods[0].kind,
        ChangeKind::Method {
            status: ChangeStatus::Modified,
            ..
        }
    ));
    assert_eq!(methods[0].path, "a b/New.java");
    assert_eq!(methods[0].old_path.as_deref(), Some("a b/Old.java"));
}
