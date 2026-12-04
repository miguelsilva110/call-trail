use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use analysis_cli::git::GitSource;
use url::Url;

use crate::error::ReviewError;

/// How git gets the token: the helper reads it from the Keychain entry `keychain_key`.
#[derive(Debug, Clone)]
pub struct Askpass {
    pub helper: PathBuf,
    pub keychain_key: String,
}

/// One bare repository per project under `root`. Nothing is ever checked out.
pub struct RepoCache {
    root: PathBuf,
    askpass: Option<Askpass>,
}

fn git_err(msg: impl Into<String>) -> ReviewError {
    ReviewError::Git(redact(&msg.into()))
}

/// Removes `user:password@` from any URL in the text.
fn redact(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("://") {
        out.push_str(&rest[..i + 3]);
        rest = &rest[i + 3..];
        let end = rest
            .find(|c: char| c == '/' || c.is_whitespace())
            .unwrap_or(rest.len());
        if let Some(at) = rest[..end].rfind('@') {
            rest = &rest[at + 1..];
        }
    }
    out.push_str(rest);
    out
}

fn safe_component(c: &str) -> bool {
    !c.is_empty()
        && c != "."
        && c != ".."
        && c.chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
}

fn safe_ref(r: &str) -> bool {
    !r.is_empty()
        && !r.starts_with('-')
        && !r.starts_with('/')
        && !r.ends_with('/')
        && !r.contains("..")
        && r.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'))
}

impl RepoCache {
    pub fn new(root: PathBuf, askpass: Option<Askpass>) -> Self {
        RepoCache { root, askpass }
    }

    /// The bare repository for a project, created on first use.
    pub fn open(&self, host_url: &str, project_path: &str) -> Result<PathBuf, ReviewError> {
        let url = Url::parse(host_url)
            .map_err(|_| ReviewError::Invalid("server URL is not valid".into()))?;
        let host = match (url.host_str(), url.port()) {
            (Some(h), Some(p)) => format!("{}_{p}", h.to_lowercase()),
            (Some(h), None) => h.to_lowercase(),
            _ => return Err(ReviewError::Invalid("server URL has no host".into())),
        };
        let mut dir = self.root.clone();
        if !safe_component(&host) {
            return Err(ReviewError::Invalid("server host is not usable".into()));
        }
        dir.push(host);
        let parts: Vec<&str> = project_path.split('/').collect();
        for (i, p) in parts.iter().enumerate() {
            if !safe_component(p) {
                return Err(ReviewError::Invalid(format!(
                    "project path '{project_path}' is not usable"
                )));
            }
            if i + 1 == parts.len() {
                dir.push(format!("{p}.git"));
            } else {
                dir.push(p);
            }
        }
        if !dir.join("HEAD").exists() {
            fs::create_dir_all(&dir).map_err(|e| git_err(e.to_string()))?;
            let out = Command::new("git")
                .args(["init", "--bare", "-q"])
                .arg(&dir)
                .output()
                .map_err(|e| git_err(format!("cannot run git: {e}")))?;
            if !out.status.success() {
                return Err(git_err(String::from_utf8_lossy(&out.stderr).trim()));
            }
        }
        Ok(dir)
    }

    pub(crate) fn git_command(&self, dir: &Path) -> Command {
        let mut c = Command::new("git");
        c.args(["-c", "credential.helper=", "-C"]).arg(dir);
        c.env("GIT_TERMINAL_PROMPT", "0");
        if let Some(a) = &self.askpass {
            c.env("GIT_ASKPASS", &a.helper);
            c.env("CALL_TRAIL_KEYCHAIN_KEY", &a.keychain_key);
        }
        c
    }

    /// Fetches the MR head and the target branch into private refs of the cache.
    pub fn fetch_mr(
        &self,
        clone_url: &str,
        dir: &Path,
        iid: u64,
        target_branch: &str,
    ) -> Result<(), ReviewError> {
        if !safe_ref(target_branch) {
            return Err(ReviewError::Invalid(format!(
                "branch name '{target_branch}' is not usable"
            )));
        }
        let head = format!("+refs/merge-requests/{iid}/head:refs/call-trail/mr/{iid}/head");
        let target = format!("+refs/heads/{target_branch}:refs/call-trail/target/{target_branch}");
        let out = self
            .git_command(dir)
            .args(["fetch", "--force", "--no-tags", "--quiet", "--", clone_url])
            .args([&head, &target])
            .output()
            .map_err(|e| git_err(format!("cannot run git: {e}")))?;
        if !out.status.success() {
            return Err(git_err(String::from_utf8_lossy(&out.stderr).trim()));
        }
        Ok(())
    }

    pub fn git_source(&self, dir: &Path) -> GitSource {
        GitSource::new(dir.to_path_buf())
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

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

    /// A "remote" with `main` and an MR head ref, like GitLab keeps them.
    fn remote() -> (tempfile::TempDir, String) {
        let t = tempfile::tempdir().unwrap();
        git(t.path(), &["init", "-q", "-b", "main"]);
        fs::write(t.path().join("a.txt"), "1").unwrap();
        git(t.path(), &["add", "-A"]);
        git(t.path(), &["commit", "-q", "-m", "one"]);
        git(t.path(), &["checkout", "-q", "-b", "feat"]);
        fs::write(t.path().join("a.txt"), "2").unwrap();
        git(t.path(), &["commit", "-q", "-am", "two"]);
        let head = git(t.path(), &["rev-parse", "HEAD"]);
        git(
            t.path(),
            &["update-ref", "refs/merge-requests/5/head", &head],
        );
        git(t.path(), &["checkout", "-q", "main"]);
        (t, head)
    }

    fn url(t: &tempfile::TempDir) -> String {
        format!("file://{}", t.path().display())
    }

    #[test]
    fn fetch_creates_refs_for_mr_head_and_target() {
        let (r, head) = remote();
        let cache_dir = tempfile::tempdir().unwrap();
        let cache = RepoCache::new(cache_dir.path().to_path_buf(), None);
        let dir = cache
            .open("https://gitlab.example.com", "team/shop")
            .unwrap();
        cache.fetch_mr(&url(&r), &dir, 5, "main").unwrap();
        assert_eq!(git(&dir, &["rev-parse", "refs/call-trail/mr/5/head"]), head);
        let main = git(r.path(), &["rev-parse", "main"]);
        assert_eq!(
            git(&dir, &["rev-parse", "refs/call-trail/target/main"]),
            main
        );
        assert!(dir.ends_with("gitlab.example.com/team/shop.git"));
    }

    #[test]
    fn force_pushed_head_updates_ref() {
        let (r, first) = remote();
        let cache_dir = tempfile::tempdir().unwrap();
        let cache = RepoCache::new(cache_dir.path().to_path_buf(), None);
        let dir = cache.open("https://g.example.com", "a/b").unwrap();
        cache.fetch_mr(&url(&r), &dir, 5, "main").unwrap();
        git(r.path(), &["checkout", "-q", "-b", "other", "main"]);
        fs::write(r.path().join("a.txt"), "3").unwrap();
        git(r.path(), &["commit", "-q", "-am", "three"]);
        let second = git(r.path(), &["rev-parse", "HEAD"]);
        assert_ne!(first, second);
        git(
            r.path(),
            &["update-ref", "refs/merge-requests/5/head", &second],
        );
        cache.fetch_mr(&url(&r), &dir, 5, "main").unwrap();
        assert_eq!(
            git(&dir, &["rev-parse", "refs/call-trail/mr/5/head"]),
            second
        );
    }

    #[test]
    fn project_path_cannot_escape_root() {
        let cache = RepoCache::new(tempfile::tempdir().unwrap().path().to_path_buf(), None);
        for p in ["../../x", "a/../b", "a//b", "", "/abs", "a/b c"] {
            assert!(
                matches!(
                    cache.open("https://g.example.com", p),
                    Err(ReviewError::Invalid(_))
                ),
                "{p}"
            );
        }
    }

    #[test]
    fn dotted_project_names_do_not_collide() {
        let cache = RepoCache::new(tempfile::tempdir().unwrap().path().to_path_buf(), None);
        let a = cache.open("https://g.example.com", "t/my.one").unwrap();
        let b = cache.open("https://g.example.com", "t/my.two").unwrap();
        assert_ne!(a, b);
        assert!(a.ends_with("t/my.one.git"));
    }

    #[test]
    fn bad_branch_names_are_rejected() {
        let (r, _) = remote();
        let cache_dir = tempfile::tempdir().unwrap();
        let cache = RepoCache::new(cache_dir.path().to_path_buf(), None);
        let dir = cache.open("https://g.example.com", "a/b").unwrap();
        for b in ["--upload-pack=x", "a..b", "", "a b", "x:y"] {
            assert!(cache.fetch_mr(&url(&r), &dir, 5, b).is_err(), "{b}");
        }
    }

    #[test]
    fn fetch_failure_error_contains_no_token() {
        let cache_dir = tempfile::tempdir().unwrap();
        let cache = RepoCache::new(cache_dir.path().to_path_buf(), None);
        let dir = cache.open("https://g.example.com", "a/b").unwrap();
        let err = cache
            .fetch_mr(
                "https://oauth2:SECRETTOKEN@127.0.0.1:1/a/b.git",
                &dir,
                1,
                "main",
            )
            .unwrap_err()
            .to_string();
        assert!(!err.contains("SECRETTOKEN"), "{err}");
    }

    #[test]
    fn redact_removes_userinfo_only() {
        assert_eq!(
            redact("fatal: unable to access 'https://u:p@h.com/x.git/': boom"),
            "fatal: unable to access 'https://h.com/x.git/': boom"
        );
        assert_eq!(redact("no urls here"), "no urls here");
        assert_eq!(redact("https://h.com/a@b"), "https://h.com/a@b");
    }

    #[test]
    fn git_env_disables_prompts_and_credential_helpers() {
        let cache = RepoCache::new(
            PathBuf::from("/tmp/x"),
            Some(Askpass {
                helper: PathBuf::from("/opt/askpass"),
                keychain_key: "gitlab-token:h".into(),
            }),
        );
        let c = cache.git_command(Path::new("/tmp/x/r.git"));
        let args: Vec<String> = c.get_args().map(|a| a.to_string_lossy().into()).collect();
        assert!(args.windows(2).any(|w| w == ["-c", "credential.helper="]));
        let env = |k: &str| {
            c.get_envs()
                .find(|(n, _)| n.to_str() == Some(k))
                .and_then(|(_, v)| v.map(|v| v.to_string_lossy().into_owned()))
        };
        assert_eq!(env("GIT_TERMINAL_PROMPT").as_deref(), Some("0"));
        assert_eq!(env("GIT_ASKPASS").as_deref(), Some("/opt/askpass"));
        assert_eq!(
            env("CALL_TRAIL_KEYCHAIN_KEY").as_deref(),
            Some("gitlab-token:h")
        );
    }
}
