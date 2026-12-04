use std::fs;
use std::path::Path;
use std::process::Command;

use review::ReviewError;
use review::host::{Decision, DiffRefs, HostProvider, LineComment, MrMeta, MrRef};
use review::repo::RepoCache;
use review::service::load_mr;
use review::settings::Settings;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "-c",
            "commit.gpgsign=false",
            "-C",
        ])
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn copy_dir(from: &Path, to: &Path) {
    for e in fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            fs::create_dir_all(&t).unwrap();
            copy_dir(&e.path(), &t);
        } else {
            fs::copy(e.path(), t).unwrap();
        }
    }
}

fn clear(dir: &Path) {
    for e in fs::read_dir(dir).unwrap() {
        let e = e.unwrap();
        if e.file_name() == ".git" {
            continue;
        }
        if e.file_type().unwrap().is_dir() {
            fs::remove_dir_all(e.path()).unwrap();
        } else {
            fs::remove_file(e.path()).unwrap();
        }
    }
}

/// A remote holding the spring-shop fixture, with `main` at the base and an MR head ref.
fn remote() -> (tempfile::TempDir, String, String) {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/spring-shop");
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    git(d, &["init", "-q", "-b", "main"]);
    copy_dir(&fixtures.join("base"), d);
    git(d, &["add", "-A"]);
    git(d, &["commit", "-q", "-m", "base"]);
    let base = git(d, &["rev-parse", "HEAD"]);
    git(d, &["checkout", "-q", "-b", "feat"]);
    clear(d);
    copy_dir(&fixtures.join("head"), d);
    git(d, &["add", "-A"]);
    git(d, &["commit", "-q", "-m", "head"]);
    let head = git(d, &["rev-parse", "HEAD"]);
    git(d, &["update-ref", "refs/merge-requests/482/head", &head]);
    git(d, &["checkout", "-q", "main"]);
    (t, base, head)
}

struct Fake(MrMeta);

impl HostProvider for Fake {
    fn fetch_mr(&self, _: &MrRef) -> Result<MrMeta, ReviewError> {
        Ok(self.0.clone())
    }
    fn submit(
        &self,
        _: &MrRef,
        _: &MrMeta,
        _: Option<&str>,
        _: &[LineComment],
        _: Decision,
    ) -> Result<(), ReviewError> {
        Ok(())
    }
}

fn meta(remote: &Path, base: &str, head: &str) -> MrMeta {
    MrMeta {
        title: "Publish OrderCreated".into(),
        author: "ana".into(),
        source_branch: "feat".into(),
        target_branch: "main".into(),
        web_url: "https://gitlab.example.com/team/shop/-/merge_requests/482".into(),
        project_id: 1,
        clone_url: format!("file://{}", remote.display()),
        diff_refs: DiffRefs {
            base_sha: base.into(),
            start_sha: base.into(),
            head_sha: head.into(),
        },
    }
}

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
    let host = Fake(meta(r.path(), &base, &head));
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
        &Fake(meta(r.path(), &base, &head)),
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
        &Fake(meta(r.path(), &base, &head)),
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
        &Fake(meta(r.path(), &base, &head)),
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
        &Fake(meta(r.path(), &base, &head2)),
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
