mod common;

use std::fs;

use common::{Fake, Shared, git, meta, remote};
use review::ReviewError;
use review::repo::RepoCache;
use review::service::load_mr;
use review::settings::Settings;

fn settings() -> Settings {
    Settings {
        server_url: "https://gitlab.example.com".into(),
    }
}

const URL: &str = "https://gitlab.example.com/team/shop/-/merge_requests/482";

#[test]
fn load_mr_returns_flows_for_fixture() {
    let (r, base, head) = remote();
    let cache_dir = tempfile::tempdir().unwrap();
    let cache = RepoCache::new(cache_dir.path().to_path_buf(), None);
    let host = Shared(Fake::new(meta(r.path(), &base, &head)));
    let view = load_mr(URL, &settings(), &host, &cache).unwrap();
    assert_eq!(view.mr.iid, 482);
    assert_eq!(view.meta.title, "Publish OrderCreated");
    assert_eq!(view.analysis.changes.len(), 9);
    assert_eq!(view.analysis.flows[0].title, "POST /orders");
}

#[test]
fn files_list_matches_diff() {
    let (r, base, head) = remote();
    let cache_dir = tempfile::tempdir().unwrap();
    let cache = RepoCache::new(cache_dir.path().to_path_buf(), None);
    let view = load_mr(
        URL,
        &settings(),
        &Shared(Fake::new(meta(r.path(), &base, &head))),
        &cache,
    )
    .unwrap();
    let paths: Vec<&str> = view.files.iter().map(|f| f.path.as_str()).collect();
    assert!(paths.contains(&"src/main/resources/application.yml"));
    assert!(
        view.files
            .iter()
            .any(|f| f.status == "added" && f.path.ends_with("events/OrderCreated.java"))
    );
    assert!(view.files.iter().all(|f| f.old_path.is_none()));
}

#[test]
fn unknown_server_url_is_rejected() {
    let (r, base, head) = remote();
    let cache_dir = tempfile::tempdir().unwrap();
    let cache = RepoCache::new(cache_dir.path().to_path_buf(), None);
    let err = load_mr(
        "https://other.example.com/team/shop/-/merge_requests/482",
        &settings(),
        &Shared(Fake::new(meta(r.path(), &base, &head))),
        &cache,
    )
    .unwrap_err();
    assert!(matches!(err, ReviewError::Url(_)));
}

#[test]
fn reloading_after_a_new_push_uses_the_new_head() {
    let (r, base, head) = remote();
    let cache_dir = tempfile::tempdir().unwrap();
    let cache = RepoCache::new(cache_dir.path().to_path_buf(), None);
    let first = load_mr(
        URL,
        &settings(),
        &Shared(Fake::new(meta(r.path(), &base, &head))),
        &cache,
    )
    .unwrap();
    // the author pushes again: one more file on the MR branch
    git(r.path(), &["checkout", "-q", "feat"]);
    fs::write(r.path().join("NOTES.md"), "hi\n").unwrap();
    git(r.path(), &["add", "-A"]);
    git(r.path(), &["commit", "-q", "-m", "more"]);
    let head2 = git(r.path(), &["rev-parse", "HEAD"]);
    git(
        r.path(),
        &["update-ref", "refs/merge-requests/482/head", &head2],
    );
    git(r.path(), &["checkout", "-q", "main"]);
    let second = load_mr(
        URL,
        &settings(),
        &Shared(Fake::new(meta(r.path(), &base, &head2))),
        &cache,
    )
    .unwrap();
    assert_eq!(
        second.analysis.changes.len(),
        first.analysis.changes.len() + 1
    );
    let ids = |v: &review::service::MrView| -> Vec<String> {
        v.analysis.changes.iter().map(|c| c.id.clone()).collect()
    };
    for id in ids(&first) {
        assert!(ids(&second).contains(&id), "unchanged change keeps its id");
    }
}
