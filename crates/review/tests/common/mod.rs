#![allow(dead_code)]

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};

use review::ReviewError;
use review::host::{Decision, DiffRefs, HostProvider, LineComment, MrMeta, MrRef};

pub fn git(dir: &Path, args: &[&str]) -> String {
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

pub fn copy_dir(from: &Path, to: &Path) {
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

pub fn clear(dir: &Path) {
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
pub fn remote() -> (tempfile::TempDir, String, String) {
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

pub type Submitted = (Option<String>, Vec<LineComment>, Decision);

pub struct Fake {
    pub meta: Mutex<MrMeta>,
    pub submits: Mutex<Vec<Submitted>>,
    pub fail_submit: Mutex<bool>,
}

impl Fake {
    pub fn new(meta: MrMeta) -> Arc<Fake> {
        Arc::new(Fake {
            meta: Mutex::new(meta),
            submits: Mutex::new(Vec::new()),
            fail_submit: Mutex::new(false),
        })
    }
}

/// Lets a test keep a handle on the fake while the app owns a boxed provider.
pub struct Shared(pub Arc<Fake>);

impl HostProvider for Shared {
    fn fetch_mr(&self, _: &MrRef) -> Result<MrMeta, ReviewError> {
        Ok(self.0.meta.lock().unwrap().clone())
    }

    fn submit(
        &self,
        _: &MrRef,
        _: &MrMeta,
        general: Option<&str>,
        lines: &[LineComment],
        decision: Decision,
    ) -> Result<(), ReviewError> {
        if *self.0.fail_submit.lock().unwrap() {
            return Err(ReviewError::Http("GitLab returned 500".into()));
        }
        self.0.submits.lock().unwrap().push((
            general.map(str::to_string),
            lines.to_vec(),
            decision,
        ));
        Ok(())
    }
}

pub fn meta(remote: &Path, base: &str, head: &str) -> MrMeta {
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
