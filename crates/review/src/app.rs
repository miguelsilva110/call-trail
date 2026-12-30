use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::credentials::{Credentials, TokenSource};
use crate::error::ReviewError;
use crate::host::{Decision, HostProvider, LineComment, LineSide};
use crate::progress::{Progress, change_order, progress, valid_line};
use crate::repo::{Askpass, RepoCache};
use crate::secrets::token_key;
use crate::service::{MrView, load_mr};
use crate::settings::Settings;
use crate::store::{CommentKind, MrKey, NewComment, PendingComment, RecentMr, Store};

pub type HostFactory =
    Arc<dyn Fn(&Settings, &str) -> Result<Box<dyn HostProvider>, ReviewError> + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingsView {
    pub server_url: Option<String>,
    pub has_token: bool,
    /// Where the token comes from: saved in the app, `GITLAB_TOKEN`, or the `glab` login.
    pub token_source: Option<TokenSource>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenMr {
    pub view: MrView,
    pub reviewed: Vec<String>,
    pub comments: Vec<PendingComment>,
    pub order: Vec<String>,
    pub progress: Progress,
}

pub struct App {
    data_dir: PathBuf,
    credentials: Credentials,
    store: Store,
    host_factory: HostFactory,
    askpass_helper: Option<PathBuf>,
    loaded: Mutex<HashMap<MrKey, MrView>>,
}

fn invalid(msg: &str) -> ReviewError {
    ReviewError::Invalid(msg.to_string())
}

impl App {
    pub fn new(
        data_dir: PathBuf,
        credentials: Credentials,
        store: Store,
        host_factory: HostFactory,
        askpass_helper: Option<PathBuf>,
    ) -> App {
        App {
            data_dir,
            credentials,
            store,
            host_factory,
            askpass_helper,
            loaded: Mutex::new(HashMap::new()),
        }
    }

    pub fn get_settings(&self) -> Result<SettingsView, ReviewError> {
        let settings = Settings::load(&self.data_dir)?;
        let token_source = settings
            .as_ref()
            .and_then(|s| self.credentials.resolve(&s.server_url))
            .map(|t| t.source);
        Ok(SettingsView {
            server_url: settings.map(|s| s.server_url),
            has_token: token_source.is_some(),
            token_source,
        })
    }

    /// The token goes to the secret store only. An empty or missing token keeps the old one.
    pub fn save_settings(&self, server_url: &str, token: Option<&str>) -> Result<(), ReviewError> {
        let url = url::Url::parse(server_url.trim())
            .ok()
            .filter(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
            .ok_or_else(|| invalid("The server URL must start with https:// and name a host."))?;
        let clean = url.as_str().trim_end_matches('/').to_string();
        Settings {
            server_url: clean.clone(),
        }
        .save(&self.data_dir)?;
        if let Some(t) = token.map(str::trim).filter(|t| !t.is_empty()) {
            self.credentials.secrets.set(&token_key(&clean), t)?;
        }
        Ok(())
    }

    fn host(&self) -> Result<(Settings, Box<dyn HostProvider>), ReviewError> {
        let settings = Settings::load(&self.data_dir)?
            .ok_or_else(|| invalid("Set the GitLab server URL and token in settings first."))?;
        let token = self.credentials.require(&settings.server_url)?.token;
        let host = (self.host_factory)(&settings, &token)?;
        Ok((settings, host))
    }

    fn loaded_view(&self, k: &MrKey) -> Result<MrView, ReviewError> {
        self.loaded
            .lock()
            .map_err(|_| invalid("internal lock error"))?
            .get(k)
            .cloned()
            .ok_or_else(|| invalid("Open the merge request first."))
    }

    pub fn open_mr(&self, url: &str) -> Result<OpenMr, ReviewError> {
        let (settings, host) = self.host()?;
        let askpass = self
            .askpass_helper
            .as_ref()
            .map(|h| Askpass { helper: h.clone() });
        let cache = RepoCache::new(self.data_dir.join("repos"), askpass);
        let view = load_mr(url, &settings, host.as_ref(), &cache)?;
        let k = MrKey {
            project: view.mr.project_path.clone(),
            iid: view.mr.iid,
        };
        self.store
            .touch_recent(&k, &view.meta.title, &view.meta.web_url)?;
        let reviewed = self.store.reviewed(&k)?;
        let order = change_order(&view.analysis);
        let progress = progress(&order, &reviewed);
        let comments = self.store.list_comments(&k)?;
        self.loaded
            .lock()
            .map_err(|_| invalid("internal lock error"))?
            .insert(k, view.clone());
        let mut reviewed: Vec<String> = reviewed.into_iter().collect();
        reviewed.sort();
        Ok(OpenMr {
            view,
            reviewed,
            comments,
            order,
            progress,
        })
    }

    pub fn list_comments(&self, k: &MrKey) -> Result<Vec<PendingComment>, ReviewError> {
        self.store.list_comments(k)
    }

    pub fn recent(&self) -> Result<Vec<RecentMr>, ReviewError> {
        self.store.recent(10)
    }

    pub fn set_reviewed(
        &self,
        k: &MrKey,
        change_id: &str,
        reviewed: bool,
    ) -> Result<Progress, ReviewError> {
        let view = self.loaded_view(k)?;
        let order = change_order(&view.analysis);
        if !order.iter().any(|id| id == change_id) {
            return Err(invalid("That change is not part of this merge request."));
        }
        self.store.set_reviewed(k, change_id, reviewed)?;
        Ok(progress(&order, &self.store.reviewed(k)?))
    }

    pub fn add_line_comment(
        &self,
        k: &MrKey,
        change_id: &str,
        side: LineSide,
        line: u32,
        body: &str,
    ) -> Result<i64, ReviewError> {
        if body.trim().is_empty() {
            return Err(invalid("The comment is empty."));
        }
        let view = self.loaded_view(k)?;
        let change = view
            .analysis
            .changes
            .iter()
            .find(|c| c.id == change_id)
            .ok_or_else(|| invalid("That change is not part of this merge request."))?;
        if !valid_line(change, side, line) {
            return Err(invalid(
                "Line comments can only go on added or removed lines.",
            ));
        }
        self.store.add_comment(
            k,
            &NewComment {
                kind: CommentKind::Line,
                body: body.to_string(),
                change_id: Some(change_id.to_string()),
                old_path: Some(
                    change
                        .old_path
                        .clone()
                        .unwrap_or_else(|| change.path.clone()),
                ),
                new_path: Some(change.path.clone()),
                side: Some(side),
                line: Some(line),
            },
        )
    }

    /// An empty body removes the general comment.
    pub fn set_general_comment(&self, k: &MrKey, body: &str) -> Result<(), ReviewError> {
        for c in self.store.list_comments(k)? {
            if c.comment.kind == CommentKind::General {
                self.store.delete_comment(c.id)?;
            }
        }
        if !body.trim().is_empty() {
            self.store.add_comment(
                k,
                &NewComment {
                    kind: CommentKind::General,
                    body: body.to_string(),
                    change_id: None,
                    old_path: None,
                    new_path: None,
                    side: None,
                    line: None,
                },
            )?;
        }
        Ok(())
    }

    pub fn edit_comment(&self, id: i64, body: &str) -> Result<(), ReviewError> {
        if body.trim().is_empty() {
            return Err(invalid("The comment is empty."));
        }
        self.store.update_comment(id, body)
    }

    pub fn delete_comment(&self, id: i64) -> Result<(), ReviewError> {
        self.store.delete_comment(id)
    }

    /// Sends the pending comments and the decision. Local comments are removed only after
    /// GitLab accepted everything, so a failure loses nothing.
    pub fn submit(&self, k: &MrKey, decision: Decision) -> Result<(), ReviewError> {
        let view = self.loaded_view(k)?;
        let comments = self.store.list_comments(k)?;
        let general = comments
            .iter()
            .find(|c| c.comment.kind == CommentKind::General)
            .map(|c| c.comment.body.clone());
        let lines: Vec<LineComment> = comments
            .iter()
            .filter(|c| c.comment.kind == CommentKind::Line)
            .filter_map(|c| {
                let c = &c.comment;
                Some(LineComment {
                    body: c.body.clone(),
                    old_path: c.old_path.clone()?,
                    new_path: c.new_path.clone()?,
                    side: c.side?,
                    line: c.line?,
                })
            })
            .collect();
        let (_, host) = self.host()?;
        host.submit(&view.mr, &view.meta, general.as_deref(), &lines, decision)?;
        self.store.clear_comments(k)
    }

    /// Text of a file at the MR's head commit, for showing unchanged code.
    pub fn read_file(&self, k: &MrKey, path: &str) -> Result<String, ReviewError> {
        use analysis::source::Source;
        if path.is_empty() || path.starts_with('/') || path.split('/').any(|p| p == "..") {
            return Err(invalid("That path is not usable."));
        }
        let view = self.loaded_view(k)?;
        let cache = RepoCache::new(self.data_dir.join("repos"), None);
        let dir = cache.open(&view.mr.host_url, &view.mr.project_path)?;
        let git = cache.git_source(&dir);
        let text = git.read_files(&view.meta.diff_refs.head_sha, &[path.to_string()])?;
        text.into_iter()
            .next()
            .flatten()
            .ok_or(ReviewError::NotFound)
    }
}
