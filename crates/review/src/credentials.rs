//! Finds the GitLab token for a server. In order: the token saved in the app (the user's
//! explicit choice), the `GITLAB_TOKEN` environment variable, then the login of the `glab`
//! command-line tool. Nothing found from the last two is copied anywhere: `glab` may refresh
//! its token, so it is asked again each time.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::error::ReviewError;
use crate::secrets::{SecretStore, token_key};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TokenSource {
    Saved,
    Env,
    Glab,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedToken {
    pub token: String,
    pub source: TokenSource,
}

/// Asks a command-line login for its token for one host (`host` or `host:port`).
pub trait GlabRunner: Send + Sync {
    fn token(&self, hostname: &str) -> Option<String>;
}

pub struct NoGlab;

impl GlabRunner for NoGlab {
    fn token(&self, _: &str) -> Option<String> {
        None
    }
}

/// The real `glab`: `glab config get token --host <hostname>`, which reads its own config or
/// keyring and does not touch the network.
pub struct GlabCli {
    path: PathBuf,
    timeout: Duration,
}

impl GlabCli {
    pub fn at(path: PathBuf, timeout: Duration) -> Self {
        GlabCli { path, timeout }
    }

    pub fn find() -> Option<GlabCli> {
        find_glab().map(|p| GlabCli::at(p, Duration::from_secs(10)))
    }
}

/// Apps started from a desktop launcher often have a short PATH, so common install folders
/// are searched too.
pub fn find_glab() -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    for d in [
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/usr/bin",
        "/snap/bin",
        "/home/linuxbrew/.linuxbrew/bin",
    ] {
        dirs.push(PathBuf::from(d));
    }
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        dirs.push(home.join(".local/bin"));
        dirs.push(home.join("go/bin"));
    }
    find_in(&dirs, &["glab", "glab.exe"])
}

pub fn find_in(dirs: &[PathBuf], names: &[&str]) -> Option<PathBuf> {
    dirs.iter()
        .flat_map(|d| names.iter().map(move |n| d.join(n)))
        .find(|p| p.is_file())
}

impl GlabRunner for GlabCli {
    fn token(&self, hostname: &str) -> Option<String> {
        let mut child = Command::new(&self.path)
            .args(["config", "get", "token", "--host", hostname])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break s,
                Ok(None) if start.elapsed() < self.timeout => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
            }
        };
        if !status.success() {
            return None;
        }
        let mut out = String::new();
        child.stdout.take()?.read_to_string(&mut out).ok()?;
        clean(&out)
    }
}

/// First line, trimmed; a token never contains whitespace.
fn clean(s: &str) -> Option<String> {
    let t = s.lines().next()?.trim();
    (!t.is_empty() && !t.contains(char::is_whitespace)).then(|| t.to_string())
}

pub type EnvLookup = Box<dyn Fn(&str) -> Option<String> + Send + Sync>;

pub struct Credentials {
    pub secrets: Box<dyn SecretStore>,
    glab: Box<dyn GlabRunner>,
    env: EnvLookup,
}

/// `host` or `host:port` of a server URL.
pub fn hostname(server_url: &str) -> Option<String> {
    let u = url::Url::parse(server_url.trim()).ok()?;
    let h = u.host_str()?.to_lowercase();
    Some(match u.port() {
        Some(p) => format!("{h}:{p}"),
        None => h,
    })
}

/// The server (`scheme://host[:port]`) named in git's prompt, such as
/// `Password for 'https://oauth2@gitlab.example.com': `.
pub fn server_from_prompt(prompt: &str) -> Option<String> {
    let start = prompt.find('\'')? + 1;
    let end = start + prompt[start..].find('\'')?;
    let u = url::Url::parse(&prompt[start..end]).ok()?;
    let mut server = format!("{}://{}", u.scheme(), u.host_str()?);
    if let Some(port) = u.port() {
        server.push_str(&format!(":{port}"));
    }
    Some(server)
}

impl Credentials {
    pub fn new(secrets: Box<dyn SecretStore>, glab: Box<dyn GlabRunner>, env: EnvLookup) -> Self {
        Credentials { secrets, glab, env }
    }

    /// Saved token, `GITLAB_TOKEN` and `glab`, as the running app sees them.
    pub fn system(secrets: Box<dyn SecretStore>) -> Self {
        let glab: Box<dyn GlabRunner> = match GlabCli::find() {
            Some(g) => Box::new(g),
            None => Box::new(NoGlab),
        };
        Credentials::new(secrets, glab, Box::new(|k| std::env::var(k).ok()))
    }

    fn env_token(&self, host: &str) -> Option<String> {
        // `GITLAB_HOST` names the one server the variable is meant for
        if let Some(h) = (self.env)("GITLAB_HOST") {
            let h = h
                .trim()
                .trim_start_matches("https://")
                .trim_start_matches("http://");
            if !h.trim_end_matches('/').eq_ignore_ascii_case(host) {
                return None;
            }
        }
        ["GITLAB_TOKEN", "GITLAB_ACCESS_TOKEN"]
            .iter()
            .find_map(|k| (self.env)(k).and_then(|v| clean(&v)))
    }

    /// A secret store that cannot be read (no Keychain service on a server, say) does not stop
    /// the other sources.
    pub fn resolve(&self, server_url: &str) -> Option<ResolvedToken> {
        if let Some(t) = self
            .secrets
            .get(&token_key(server_url))
            .ok()
            .flatten()
            .and_then(|t| clean(&t))
        {
            return Some(ResolvedToken {
                token: t,
                source: TokenSource::Saved,
            });
        }
        let host = hostname(server_url)?;
        if let Some(t) = self.env_token(&host) {
            return Some(ResolvedToken {
                token: t,
                source: TokenSource::Env,
            });
        }
        self.glab.token(&host).map(|t| ResolvedToken {
            token: t,
            source: TokenSource::Glab,
        })
    }

    pub fn require(&self, server_url: &str) -> Result<ResolvedToken, ReviewError> {
        self.resolve(server_url).ok_or(ReviewError::Auth)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use super::*;
    use crate::secrets::MemoryStore;

    const SERVER: &str = "https://gitlab.example.com";

    struct FakeGlab {
        token: Option<String>,
        asked: Mutex<Vec<String>>,
    }

    impl GlabRunner for std::sync::Arc<FakeGlab> {
        fn token(&self, hostname: &str) -> Option<String> {
            self.asked.lock().unwrap().push(hostname.to_string());
            self.token.clone()
        }
    }

    fn fake(token: Option<&str>) -> std::sync::Arc<FakeGlab> {
        std::sync::Arc::new(FakeGlab {
            token: token.map(str::to_string),
            asked: Mutex::new(vec![]),
        })
    }

    fn creds(
        saved: Option<&str>,
        env: &[(&str, &str)],
        glab: &std::sync::Arc<FakeGlab>,
    ) -> Credentials {
        let secrets = MemoryStore::default();
        if let Some(s) = saved {
            secrets.set(&token_key(SERVER), s).unwrap();
        }
        let env: HashMap<String, String> = env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        Credentials::new(
            Box::new(secrets),
            Box::new(glab.clone()),
            Box::new(move |k| env.get(k).cloned()),
        )
    }

    fn source(c: &Credentials) -> Option<(String, TokenSource)> {
        c.resolve(SERVER).map(|r| (r.token, r.source))
    }

    #[test]
    fn saved_token_wins_over_env_and_glab() {
        let g = fake(Some("from-glab"));
        let c = creds(Some("saved"), &[("GITLAB_TOKEN", "from-env")], &g);
        assert_eq!(source(&c), Some(("saved".into(), TokenSource::Saved)));
        assert!(g.asked.lock().unwrap().is_empty());
    }

    #[test]
    fn env_token_beats_glab() {
        let g = fake(Some("from-glab"));
        let c = creds(None, &[("GITLAB_TOKEN", "from-env")], &g);
        assert_eq!(source(&c), Some(("from-env".into(), TokenSource::Env)));
        let c = creds(None, &[("GITLAB_ACCESS_TOKEN", "alt")], &g);
        assert_eq!(source(&c), Some(("alt".into(), TokenSource::Env)));
    }

    #[test]
    fn env_token_is_ignored_for_another_gitlab_host() {
        let g = fake(None);
        let env = [
            ("GITLAB_TOKEN", "t"),
            ("GITLAB_HOST", "https://other.example.com/"),
        ];
        assert_eq!(source(&creds(None, &env, &g)), None);
        let env = [("GITLAB_TOKEN", "t"), ("GITLAB_HOST", "gitlab.example.com")];
        assert_eq!(
            source(&creds(None, &env, &g)),
            Some(("t".into(), TokenSource::Env))
        );
    }

    #[test]
    fn glab_is_the_last_resort_and_gets_host_and_port() {
        let g = fake(Some("from-glab"));
        let c = creds(None, &[], &g);
        assert_eq!(source(&c), Some(("from-glab".into(), TokenSource::Glab)));
        assert_eq!(*g.asked.lock().unwrap(), ["gitlab.example.com"]);
        c.resolve("https://Git.Example.com:8443/sub");
        assert_eq!(g.asked.lock().unwrap()[1], "git.example.com:8443");
    }

    #[test]
    fn blank_values_do_not_count_and_nothing_found_is_none() {
        let g = fake(None);
        let c = creds(Some("  "), &[("GITLAB_TOKEN", " \n")], &g);
        assert_eq!(source(&c), None);
        assert!(matches!(c.require(SERVER), Err(ReviewError::Auth)));
        assert_eq!(c.resolve("not a url"), None);
    }

    #[test]
    fn unreadable_secret_store_falls_through() {
        struct Broken;
        impl SecretStore for Broken {
            fn get(&self, _: &str) -> Result<Option<String>, ReviewError> {
                Err(ReviewError::Keychain("no service".into()))
            }
            fn set(&self, _: &str, _: &str) -> Result<(), ReviewError> {
                Err(ReviewError::Keychain("no service".into()))
            }
            fn delete(&self, _: &str) -> Result<(), ReviewError> {
                Ok(())
            }
        }
        let g = fake(Some("from-glab"));
        let c = Credentials::new(Box::new(Broken), Box::new(g), Box::new(|_| None));
        assert_eq!(c.resolve(SERVER).unwrap().source, TokenSource::Glab);
    }

    #[test]
    fn server_comes_from_git_prompts() {
        assert_eq!(
            server_from_prompt("Password for 'https://oauth2@gitlab.example.com': ").as_deref(),
            Some("https://gitlab.example.com")
        );
        assert_eq!(
            server_from_prompt("Username for 'https://h.example.com:8443': ").as_deref(),
            Some("https://h.example.com:8443")
        );
        assert_eq!(server_from_prompt("Password: "), None);
    }

    #[test]
    fn clean_keeps_the_first_line_only_and_rejects_spaces() {
        assert_eq!(clean("glpat-abc\nmore"), Some("glpat-abc".into()));
        assert_eq!(clean("two words"), None);
        assert_eq!(clean(""), None);
    }

    #[test]
    fn find_in_returns_the_first_existing_candidate() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        std::fs::write(b.path().join("glab"), "x").unwrap();
        let dirs = [a.path().to_path_buf(), b.path().to_path_buf()];
        assert_eq!(find_in(&dirs, &["glab"]), Some(b.path().join("glab")));
        assert_eq!(find_in(&dirs, &["nope"]), None);
    }

    #[cfg(unix)]
    mod cli {
        use std::os::unix::fs::PermissionsExt;

        use super::*;

        fn script(body: &str) -> (tempfile::TempDir, PathBuf) {
            let d = tempfile::tempdir().unwrap();
            let p = d.path().join("glab");
            std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            (d, p)
        }

        #[test]
        fn runs_config_get_token_for_the_host() {
            let (_d, p) = script(
                r#"[ "$1 $2 $3 $4 $5" = "config get token --host h.example.com:8443" ] && echo glpat-xyz || echo wrong-args"#,
            );
            let g = GlabCli::at(p, Duration::from_secs(5));
            assert_eq!(g.token("h.example.com:8443").as_deref(), Some("glpat-xyz"));
        }

        #[test]
        fn empty_output_failure_and_missing_binary_give_none() {
            let (_d, p) = script("echo");
            assert_eq!(GlabCli::at(p, Duration::from_secs(5)).token("h"), None);
            let (_d, p) = script("echo tok; exit 1");
            assert_eq!(GlabCli::at(p, Duration::from_secs(5)).token("h"), None);
            let g = GlabCli::at(PathBuf::from("/nonexistent/glab"), Duration::from_secs(1));
            assert_eq!(g.token("h"), None);
        }

        #[test]
        fn a_hanging_glab_is_stopped_at_the_timeout() {
            let (_d, p) = script("sleep 30");
            let started = Instant::now();
            let g = GlabCli::at(p, Duration::from_millis(300));
            assert_eq!(g.token("h"), None);
            assert!(started.elapsed() < Duration::from_secs(5));
        }
    }
}
