mod common;

use std::sync::Arc;

use analysis::model::{ChangeKind, DiffLine};
use common::{Fake, Shared, meta, remote};
use review::ReviewError;
use review::app::{App, HostFactory};
use review::credentials::{Credentials, GlabRunner, NoGlab, TokenSource};
use review::host::{Decision, LineSide};
use review::secrets::{MemoryStore, SecretStore, token_key};
use review::store::{CommentKind, MrKey, Store};

const URL: &str = "https://gitlab.example.com/team/shop/-/merge_requests/482";
const SERVER: &str = "https://gitlab.example.com";

struct Fixture {
    app: App,
    fake: Arc<Fake>,
    data: tempfile::TempDir,
    _remote: tempfile::TempDir,
}

fn setup(with_token: bool) -> Fixture {
    let (r, base, head) = remote();
    let fake = Fake::new(meta(r.path(), &base, &head));
    let data = tempfile::tempdir().unwrap();
    let f2 = fake.clone();
    let factory: HostFactory = Arc::new(move |_, _| Ok(Box::new(Shared(f2.clone()))));
    let secrets = MemoryStore::default();
    if with_token {
        secrets.set(&token_key(SERVER), "glpat-x").unwrap();
    }
    let app = App::new(
        data.path().to_path_buf(),
        Credentials::new(Box::new(secrets), Box::new(NoGlab), Box::new(|_| None)),
        Store::open(&data.path().join("review.db")).unwrap(),
        factory,
        None,
    );
    Fixture {
        app,
        fake,
        data,
        _remote: r,
    }
}

fn configured() -> Fixture {
    let f = setup(true);
    f.app.save_settings(SERVER, None).unwrap();
    f
}

fn key() -> MrKey {
    MrKey {
        project: "team/shop".into(),
        iid: 482,
    }
}

/// Some change with an added line, and the new-side number of that line.
fn added_line(m: &review::app::OpenMr) -> (String, u32) {
    for c in &m.view.analysis.changes {
        if matches!(c.kind, ChangeKind::Hunk { .. }) {
            continue;
        }
        for h in &c.hunks {
            let mut new = h.new_start;
            for l in &h.lines {
                match l {
                    DiffLine::Added { .. } => return (c.id.clone(), new),
                    DiffLine::Context { .. } => new += 1,
                    DiffLine::Removed { .. } => {}
                }
            }
        }
    }
    panic!("no added line in fixture");
}

#[test]
fn open_mr_returns_marks_and_comments() {
    let f = configured();
    let m = f.app.open_mr(URL).unwrap();
    assert_eq!(m.progress.total, 9);
    assert_eq!(m.progress.reviewed, 0);
    let first = m.order[0].clone();
    let p = f.app.set_reviewed(&key(), &first, true).unwrap();
    assert_eq!(p.reviewed, 1);
    let (cid, line) = added_line(&m);
    f.app
        .add_line_comment(&key(), &cid, LineSide::New, line, "why?")
        .unwrap();
    f.app.set_general_comment(&key(), "overall").unwrap();

    let again = f.app.open_mr(URL).unwrap();
    assert_eq!(again.reviewed, vec![first]);
    assert_eq!(again.comments.len(), 2);
    assert_eq!(again.progress.reviewed, 1);
    assert_eq!(f.app.recent().unwrap()[0].iid, 482);
}

#[test]
fn save_settings_keeps_token_out_of_settings_file() {
    let f = setup(false);
    assert!(!f.app.get_settings().unwrap().has_token);
    f.app
        .save_settings("https://gitlab.example.com/", Some("glpat-secret"))
        .unwrap();
    let v = f.app.get_settings().unwrap();
    assert_eq!(v.server_url.as_deref(), Some(SERVER));
    assert!(v.has_token);
    let text = std::fs::read_to_string(f.data.path().join("settings.json")).unwrap();
    assert!(!text.contains("glpat-secret"));
    // saving again without a token keeps the stored one
    f.app.save_settings(SERVER, Some("  ")).unwrap();
    assert!(f.app.get_settings().unwrap().has_token);
    assert!(f.app.save_settings("ftp://x", None).is_err());
    assert!(f.app.save_settings("not a url", None).is_err());
}

#[test]
fn open_without_settings_or_token_fails_clearly() {
    let f = setup(false);
    assert!(matches!(f.app.open_mr(URL), Err(ReviewError::Invalid(_))));
    f.app.save_settings(SERVER, None).unwrap();
    assert!(matches!(f.app.open_mr(URL), Err(ReviewError::Auth)));
}

#[test]
fn line_comment_on_context_line_is_rejected() {
    let f = configured();
    let m = f.app.open_mr(URL).unwrap();
    let (cid, line) = added_line(&m);
    for bad in [line + 5000, 0] {
        let r = f
            .app
            .add_line_comment(&key(), &cid, LineSide::New, bad, "x");
        assert!(matches!(r, Err(ReviewError::Invalid(_))), "line {bad}");
    }
    assert!(
        f.app
            .add_line_comment(&key(), &cid, LineSide::New, line, "  ")
            .is_err()
    );
    assert!(
        f.app
            .add_line_comment(&key(), "nope", LineSide::New, line, "x")
            .is_err()
    );
    assert!(
        f.app
            .add_line_comment(&key(), &cid, LineSide::New, line, "ok")
            .is_ok()
    );
}

#[test]
fn marking_an_unknown_change_is_rejected() {
    let f = configured();
    f.app.open_mr(URL).unwrap();
    assert!(f.app.set_reviewed(&key(), "not-a-change", true).is_err());
    let other = MrKey {
        project: "x/y".into(),
        iid: 1,
    };
    assert!(f.app.set_reviewed(&other, "a", true).is_err());
}

#[test]
fn submit_sends_comments_then_clears_them() {
    let f = configured();
    let m = f.app.open_mr(URL).unwrap();
    let (cid, line) = added_line(&m);
    f.app
        .add_line_comment(&key(), &cid, LineSide::New, line, "why?")
        .unwrap();
    f.app.set_general_comment(&key(), "overall").unwrap();
    f.app.submit(&key(), Decision::Approve).unwrap();
    let subs = f.fake.submits.lock().unwrap();
    assert_eq!(subs.len(), 1);
    assert_eq!(subs[0].0.as_deref(), Some("overall"));
    assert_eq!(subs[0].1.len(), 1);
    assert_eq!(subs[0].1[0].line, line);
    assert_eq!(subs[0].1[0].side, LineSide::New);
    assert_eq!(subs[0].2, Decision::Approve);
    drop(subs);
    assert!(f.app.open_mr(URL).unwrap().comments.is_empty());
}

#[test]
fn failed_submit_keeps_comments() {
    let f = configured();
    let m = f.app.open_mr(URL).unwrap();
    let (cid, line) = added_line(&m);
    f.app
        .add_line_comment(&key(), &cid, LineSide::New, line, "why?")
        .unwrap();
    *f.fake.fail_submit.lock().unwrap() = true;
    assert!(f.app.submit(&key(), Decision::RequestChanges).is_err());
    assert_eq!(f.app.open_mr(URL).unwrap().comments.len(), 1);
}

#[test]
fn approve_with_no_comments_works() {
    let f = configured();
    f.app.open_mr(URL).unwrap();
    f.app.submit(&key(), Decision::Approve).unwrap();
    let subs = f.fake.submits.lock().unwrap();
    assert_eq!((subs[0].0.clone(), subs[0].1.len()), (None, 0));
}

#[test]
fn request_changes_with_only_general_comment_works() {
    let f = configured();
    f.app.open_mr(URL).unwrap();
    f.app.set_general_comment(&key(), "needs work").unwrap();
    f.app.submit(&key(), Decision::RequestChanges).unwrap();
    let subs = f.fake.submits.lock().unwrap();
    assert_eq!(subs[0].0.as_deref(), Some("needs work"));
    assert_eq!(subs[0].2, Decision::RequestChanges);
}

#[test]
fn general_comment_can_be_cleared_and_comments_edited() {
    let f = configured();
    f.app.open_mr(URL).unwrap();
    f.app.set_general_comment(&key(), "one").unwrap();
    f.app.set_general_comment(&key(), "two").unwrap();
    let c = f.app.open_mr(URL).unwrap().comments;
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].comment.kind, CommentKind::General);
    f.app.edit_comment(c[0].id, "three").unwrap();
    assert_eq!(
        f.app.open_mr(URL).unwrap().comments[0].comment.body,
        "three"
    );
    f.app.set_general_comment(&key(), "").unwrap();
    assert!(f.app.open_mr(URL).unwrap().comments.is_empty());
}

#[test]
fn read_file_returns_head_text_and_rejects_bad_paths() {
    let f = configured();
    let m = f.app.open_mr(URL).unwrap();
    let path = m.view.files[0].path.clone();
    assert!(!f.app.read_file(&key(), &path).unwrap().is_empty());
    assert!(f.app.read_file(&key(), "../etc/passwd").is_err());
    assert!(f.app.read_file(&key(), "/abs").is_err());
    assert!(matches!(
        f.app.read_file(&key(), "no/such/file.java"),
        Err(ReviewError::NotFound)
    ));
}

struct FixedGlab;

impl GlabRunner for FixedGlab {
    fn token(&self, host: &str) -> Option<String> {
        (host == "gitlab.example.com").then(|| "glpat-from-glab".to_string())
    }
}

#[test]
fn a_glab_login_is_enough_to_open_a_merge_request() {
    let (r, base, head) = remote();
    let fake = Fake::new(meta(r.path(), &base, &head));
    let data = tempfile::tempdir().unwrap();
    let seen = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let (f2, s2) = (fake.clone(), seen.clone());
    let factory: HostFactory = Arc::new(move |_, token| {
        s2.lock().unwrap().push(token.to_string());
        Ok(Box::new(Shared(f2.clone())))
    });
    let app = App::new(
        data.path().to_path_buf(),
        Credentials::new(
            Box::new(MemoryStore::default()),
            Box::new(FixedGlab),
            Box::new(|_| None),
        ),
        Store::open(&data.path().join("review.db")).unwrap(),
        factory,
        None,
    );
    app.save_settings(SERVER, None).unwrap();
    let v = app.get_settings().unwrap();
    assert!(v.has_token);
    assert_eq!(v.token_source, Some(TokenSource::Glab));
    app.open_mr(URL).unwrap();
    assert_eq!(*seen.lock().unwrap(), ["glpat-from-glab"]);
    // the glab token is used but not copied anywhere
    let text = std::fs::read_to_string(data.path().join("settings.json")).unwrap();
    assert!(!text.contains("glpat"));
}

#[test]
fn a_saved_token_is_reported_as_saved() {
    let f = setup(false);
    f.app.save_settings(SERVER, Some("glpat-x")).unwrap();
    assert_eq!(
        f.app.get_settings().unwrap().token_source,
        Some(TokenSource::Saved)
    );
}
