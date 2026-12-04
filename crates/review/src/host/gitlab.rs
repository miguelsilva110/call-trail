use std::time::Duration;

use reqwest::StatusCode;
use reqwest::blocking::{Client, RequestBuilder, Response};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Decision, DiffRefs, HostProvider, LineComment, LineSide, MrMeta, MrRef};
use crate::error::ReviewError;

/// GitLab's REST API v4 with a personal access token.
///
/// "Request changes" is a newer GitLab feature that this version does not call. It posts the
/// comments plus a general note saying changes are requested, which works on every version.
pub struct GitLab {
    api: String,
    token: String,
    client: Client,
}

#[derive(Deserialize)]
struct MrPayload {
    title: String,
    #[serde(default)]
    author: Option<Author>,
    source_branch: String,
    target_branch: String,
    web_url: String,
    project_id: u64,
    diff_refs: Option<DiffRefs>,
}

#[derive(Deserialize)]
struct Author {
    #[serde(default)]
    username: String,
}

#[derive(Deserialize)]
struct ProjectPayload {
    http_url_to_repo: String,
}

#[derive(Deserialize)]
struct DraftPayload {
    note: String,
    position: Option<DraftPosition>,
}

#[derive(Deserialize)]
struct DraftPosition {
    old_path: Option<String>,
    new_path: Option<String>,
    old_line: Option<u32>,
    new_line: Option<u32>,
}

fn encode(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

fn net(e: reqwest::Error) -> ReviewError {
    ReviewError::Http(format!("Cannot reach GitLab: {}", e.without_url()))
}

fn check(resp: Response) -> Result<Response, ReviewError> {
    match resp.status() {
        s if s.is_success() => Ok(resp),
        StatusCode::UNAUTHORIZED => Err(ReviewError::Auth),
        StatusCode::FORBIDDEN => Err(ReviewError::Forbidden),
        StatusCode::NOT_FOUND => Err(ReviewError::NotFound),
        s => Err(ReviewError::Http(format!("GitLab returned {s}"))),
    }
}

impl GitLab {
    pub fn new(server_url: &str, token: &str) -> Result<GitLab, ReviewError> {
        let client = Client::builder()
            .timeout(Duration::from_secs(30))
            .user_agent("call-trail")
            .build()
            .map_err(net)?;
        Ok(GitLab {
            api: format!("{}/api/v4", server_url.trim().trim_end_matches('/')),
            token: token.to_string(),
            client,
        })
    }

    fn get(&self, path: &str) -> RequestBuilder {
        self.client
            .get(format!("{}{path}", self.api))
            .header("PRIVATE-TOKEN", &self.token)
    }

    fn post(&self, path: &str) -> RequestBuilder {
        self.client
            .post(format!("{}{path}", self.api))
            .header("PRIVATE-TOKEN", &self.token)
    }

    fn mr_path(mr: &MrRef) -> String {
        format!(
            "/projects/{}/merge_requests/{}",
            encode(&mr.project_path),
            mr.iid
        )
    }

    pub fn version(&self) -> Result<(u32, u32), ReviewError> {
        let v: Value = check(self.get("/version").send().map_err(net)?)?
            .json()
            .map_err(net)?;
        let text = v["version"].as_str().unwrap_or("");
        let mut parts = text.split(['.', '-']).map(|p| p.parse::<u32>());
        match (parts.next(), parts.next()) {
            (Some(Ok(major)), Some(Ok(minor))) => Ok((major, minor)),
            _ => Err(ReviewError::Http(
                "GitLab returned a version this app cannot read".into(),
            )),
        }
    }

    fn drafts(&self, mr: &MrRef) -> Result<Vec<DraftPayload>, ReviewError> {
        check(
            self.get(&format!("{}/draft_notes", Self::mr_path(mr)))
                .send()
                .map_err(net)?,
        )?
        .json()
        .map_err(net)
    }

    fn add_draft(&self, mr: &MrRef, body: Value) -> Result<(), ReviewError> {
        check(
            self.post(&format!("{}/draft_notes", Self::mr_path(mr)))
                .json(&body)
                .send()
                .map_err(net)?,
        )
        .map(|_| ())
    }
}

fn line_matches(d: &DraftPayload, c: &LineComment) -> bool {
    let Some(p) = &d.position else {
        return false;
    };
    d.note == c.body
        && p.new_path.as_deref() == Some(c.new_path.as_str())
        && match c.side {
            LineSide::New => p.new_line == Some(c.line),
            LineSide::Old => p.old_line == Some(c.line) && p.new_line.is_none(),
        }
}

impl HostProvider for GitLab {
    fn fetch_mr(&self, mr: &MrRef) -> Result<MrMeta, ReviewError> {
        let p: MrPayload = check(self.get(&Self::mr_path(mr)).send().map_err(net)?)?
            .json()
            .map_err(net)?;
        let diff_refs = p.diff_refs.ok_or_else(|| {
            ReviewError::Http("GitLab has not computed the diff for this merge request yet".into())
        })?;
        let project: ProjectPayload = check(
            self.get(&format!("/projects/{}", p.project_id))
                .send()
                .map_err(net)?,
        )?
        .json()
        .map_err(net)?;
        Ok(MrMeta {
            title: p.title,
            author: p.author.map(|a| a.username).unwrap_or_default(),
            source_branch: p.source_branch,
            target_branch: p.target_branch,
            web_url: p.web_url,
            project_id: p.project_id,
            clone_url: project.http_url_to_repo,
            diff_refs,
        })
    }

    fn submit(
        &self,
        mr: &MrRef,
        meta: &MrMeta,
        general: Option<&str>,
        lines: &[LineComment],
        decision: Decision,
    ) -> Result<(), ReviewError> {
        let general_note = match (general.filter(|g| !g.trim().is_empty()), decision) {
            (Some(g), Decision::RequestChanges) => Some(format!("{g}\n\nChanges requested.")),
            (None, Decision::RequestChanges) => Some("Changes requested.".to_string()),
            (Some(g), Decision::Approve) => Some(g.to_string()),
            (None, Decision::Approve) => None,
        };
        // A failed earlier attempt may have left drafts behind; do not add them twice.
        let existing = self.drafts(mr)?;
        if let Some(note) = &general_note
            && !existing
                .iter()
                .any(|d| d.position.is_none() && &d.note == note)
        {
            self.add_draft(mr, json!({ "note": note }))?;
        }
        for c in lines {
            if existing.iter().any(|d| line_matches(d, c)) {
                continue;
            }
            let mut position = json!({
                "position_type": "text",
                "base_sha": meta.diff_refs.base_sha,
                "start_sha": meta.diff_refs.start_sha,
                "head_sha": meta.diff_refs.head_sha,
                "old_path": c.old_path,
                "new_path": c.new_path,
            });
            match c.side {
                LineSide::New => position["new_line"] = json!(c.line),
                LineSide::Old => position["old_line"] = json!(c.line),
            }
            self.add_draft(mr, json!({ "note": c.body, "position": position }))?;
        }
        check(
            self.post(&format!("{}/draft_notes/bulk_publish", Self::mr_path(mr)))
                .send()
                .map_err(net)?,
        )?;
        if decision == Decision::Approve {
            check(
                self.post(&format!("{}/approve", Self::mr_path(mr)))
                    .send()
                    .map_err(net)?,
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use httpmock::prelude::*;

    use super::*;

    const TOKEN: &str = "glpat-secret-token";

    fn mr(server: &MockServer) -> MrRef {
        MrRef {
            host_url: server.base_url(),
            project_path: "group/sub/project".into(),
            iid: 482,
        }
    }

    fn client(server: &MockServer) -> GitLab {
        GitLab::new(&server.base_url(), TOKEN).unwrap()
    }

    fn meta() -> MrMeta {
        MrMeta {
            title: "t".into(),
            author: "a".into(),
            source_branch: "s".into(),
            target_branch: "main".into(),
            web_url: "u".into(),
            project_id: 7,
            clone_url: "c".into(),
            diff_refs: DiffRefs {
                base_sha: "b".into(),
                start_sha: "st".into(),
                head_sha: "h".into(),
            },
        }
    }

    const MR_PATH: &str = "/api/v4/projects/group%2Fsub%2Fproject/merge_requests/482";

    fn mock_mr(server: &MockServer) {
        server.mock(|when, then| {
            when.method(GET)
                .path(MR_PATH)
                .header("PRIVATE-TOKEN", TOKEN);
            then.status(200).json_body(json!({
                "title": "Publish OrderCreated",
                "author": {"username": "ana"},
                "source_branch": "feat/x",
                "target_branch": "main",
                "web_url": "https://gitlab.example.com/group/sub/project/-/merge_requests/482",
                "project_id": 7,
                "diff_refs": {"base_sha": "b1", "start_sha": "s1", "head_sha": "h1"}
            }));
        });
        server.mock(|when, then| {
            when.method(GET).path("/api/v4/projects/7");
            then.status(200).json_body(json!({
                "http_url_to_repo": "https://gitlab.example.com/group/sub/project.git"
            }));
        });
    }

    #[test]
    fn fetch_mr_maps_fields() {
        let server = MockServer::start();
        mock_mr(&server);
        let m = client(&server).fetch_mr(&mr(&server)).unwrap();
        assert_eq!(m.title, "Publish OrderCreated");
        assert_eq!(m.author, "ana");
        assert_eq!(m.target_branch, "main");
        assert_eq!(m.project_id, 7);
        assert_eq!(
            m.clone_url,
            "https://gitlab.example.com/group/sub/project.git"
        );
        assert_eq!(m.diff_refs.base_sha, "b1");
        assert_eq!(m.diff_refs.head_sha, "h1");
    }

    #[test]
    fn server_path_prefix_is_kept() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(GET).path("/gitlab/api/v4/version");
            then.status(200).json_body(json!({"version": "17.3.1-ee"}));
        });
        let c = GitLab::new(&format!("{}/gitlab/", server.base_url()), TOKEN).unwrap();
        assert_eq!(c.version().unwrap(), (17, 3));
    }

    #[test]
    fn unauthorized_forbidden_and_not_found_map_distinctly() {
        let server = MockServer::start();
        for (status, want) in [
            (401, ReviewError::Auth),
            (403, ReviewError::Forbidden),
            (404, ReviewError::NotFound),
        ] {
            let mut m = server.mock(|when, then| {
                when.method(GET).path(MR_PATH);
                then.status(status).body("{}");
            });
            assert_eq!(client(&server).fetch_mr(&mr(&server)), Err(want));
            m.delete();
        }
        server.mock(|when, then| {
            when.method(GET).path(MR_PATH);
            then.status(500);
        });
        let err = client(&server).fetch_mr(&mr(&server)).unwrap_err();
        assert!(matches!(err, ReviewError::Http(m) if m.contains("500")));
    }

    #[test]
    fn error_text_never_contains_token() {
        let c = GitLab::new("http://127.0.0.1:1", TOKEN).unwrap();
        let r = MrRef {
            host_url: "http://127.0.0.1:1".into(),
            project_path: "a/b".into(),
            iid: 1,
        };
        let text = c.fetch_mr(&r).unwrap_err().to_string();
        assert!(!text.contains(TOKEN), "{text}");
    }

    #[test]
    fn missing_diff_refs_is_an_error() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(GET).path(MR_PATH);
            then.status(200).json_body(json!({
                "title": "t", "source_branch": "s", "target_branch": "m",
                "web_url": "u", "project_id": 7, "diff_refs": null
            }));
        });
        assert!(matches!(
            client(&server).fetch_mr(&mr(&server)),
            Err(ReviewError::Http(_))
        ));
    }

    #[test]
    fn version_parses_major_minor() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(GET).path("/api/v4/version");
            then.status(200).json_body(json!({"version": "16.11.0"}));
        });
        assert_eq!(client(&server).version().unwrap(), (16, 11));
    }

    fn line(side: LineSide, n: u32, body: &str) -> LineComment {
        LineComment {
            body: body.into(),
            old_path: "A.java".into(),
            new_path: "A.java".into(),
            side,
            line: n,
        }
    }

    fn drafts_mock<'a>(server: &'a MockServer, existing: Value) -> httpmock::Mock<'a> {
        server.mock(|when, then| {
            when.method(GET).path(format!("{MR_PATH}/draft_notes"));
            then.status(200).json_body(existing);
        })
    }

    #[test]
    fn submit_creates_drafts_publishes_then_approves() {
        let server = MockServer::start();
        drafts_mock(&server, json!([]));
        let general = server.mock(|when, then| {
            when.method(POST)
                .path(format!("{MR_PATH}/draft_notes"))
                .json_body(json!({"note": "Looks good overall"}));
            then.status(201).json_body(json!({"id": 1}));
        });
        let new_line = server.mock(|when, then| {
            when.method(POST)
                .path(format!("{MR_PATH}/draft_notes"))
                .header("PRIVATE-TOKEN", TOKEN)
                .json_body(json!({
                    "note": "why?",
                    "position": {
                        "position_type": "text", "base_sha": "b", "start_sha": "st",
                        "head_sha": "h", "old_path": "A.java", "new_path": "A.java",
                        "new_line": 12
                    }
                }));
            then.status(201).json_body(json!({"id": 2}));
        });
        let publish = server.mock(|when, then| {
            when.method(POST)
                .path(format!("{MR_PATH}/draft_notes/bulk_publish"));
            then.status(204);
        });
        let approve = server.mock(|when, then| {
            when.method(POST).path(format!("{MR_PATH}/approve"));
            then.status(201).json_body(json!({}));
        });
        client(&server)
            .submit(
                &mr(&server),
                &meta(),
                Some("Looks good overall"),
                &[line(LineSide::New, 12, "why?")],
                Decision::Approve,
            )
            .unwrap();
        general.assert();
        new_line.assert();
        publish.assert();
        approve.assert();
    }

    #[test]
    fn line_comment_on_old_side_sends_old_line() {
        let server = MockServer::start();
        drafts_mock(&server, json!([]));
        let m = server.mock(|when, then| {
            when.method(POST)
                .path(format!("{MR_PATH}/draft_notes"))
                .json_body(json!({
                    "note": "removed why",
                    "position": {
                        "position_type": "text", "base_sha": "b", "start_sha": "st",
                        "head_sha": "h", "old_path": "A.java", "new_path": "A.java",
                        "old_line": 3
                    }
                }));
            then.status(201).json_body(json!({"id": 1}));
        });
        server.mock(|when, then| {
            when.method(POST)
                .path(format!("{MR_PATH}/draft_notes/bulk_publish"));
            then.status(204);
        });
        server.mock(|when, then| {
            when.method(POST).path(format!("{MR_PATH}/approve"));
            then.status(201).json_body(json!({}));
        });
        client(&server)
            .submit(
                &mr(&server),
                &meta(),
                None,
                &[line(LineSide::Old, 3, "removed why")],
                Decision::Approve,
            )
            .unwrap();
        m.assert();
    }

    #[test]
    fn retry_skips_existing_drafts() {
        let server = MockServer::start();
        drafts_mock(
            &server,
            json!([
                {"note": "why?", "position": {"old_path": "A.java", "new_path": "A.java", "new_line": 12, "old_line": null}},
                {"note": "Changes requested.", "position": null}
            ]),
        );
        let create = server.mock(|when, then| {
            when.method(POST).path(format!("{MR_PATH}/draft_notes"));
            then.status(201).json_body(json!({"id": 9}));
        });
        let publish = server.mock(|when, then| {
            when.method(POST)
                .path(format!("{MR_PATH}/draft_notes/bulk_publish"));
            then.status(204);
        });
        client(&server)
            .submit(
                &mr(&server),
                &meta(),
                None,
                &[line(LineSide::New, 12, "why?")],
                Decision::RequestChanges,
            )
            .unwrap();
        assert_eq!(create.calls(), 0);
        publish.assert();
    }

    #[test]
    fn request_changes_adds_note_and_does_not_approve() {
        let server = MockServer::start();
        drafts_mock(&server, json!([]));
        let note = server.mock(|when, then| {
            when.method(POST)
                .path(format!("{MR_PATH}/draft_notes"))
                .json_body(json!({"note": "Please fix X\n\nChanges requested."}));
            then.status(201).json_body(json!({"id": 1}));
        });
        server.mock(|when, then| {
            when.method(POST)
                .path(format!("{MR_PATH}/draft_notes/bulk_publish"));
            then.status(204);
        });
        let approve = server.mock(|when, then| {
            when.method(POST).path(format!("{MR_PATH}/approve"));
            then.status(201).json_body(json!({}));
        });
        client(&server)
            .submit(
                &mr(&server),
                &meta(),
                Some("Please fix X"),
                &[],
                Decision::RequestChanges,
            )
            .unwrap();
        note.assert();
        assert_eq!(approve.calls(), 0);
    }

    #[test]
    fn publish_failure_returns_error_and_does_not_approve() {
        let server = MockServer::start();
        drafts_mock(&server, json!([]));
        server.mock(|when, then| {
            when.method(POST).path(format!("{MR_PATH}/draft_notes"));
            then.status(201).json_body(json!({"id": 1}));
        });
        server.mock(|when, then| {
            when.method(POST)
                .path(format!("{MR_PATH}/draft_notes/bulk_publish"));
            then.status(500);
        });
        let approve = server.mock(|when, then| {
            when.method(POST).path(format!("{MR_PATH}/approve"));
            then.status(201).json_body(json!({}));
        });
        let r = client(&server).submit(
            &mr(&server),
            &meta(),
            None,
            &[line(LineSide::New, 1, "x")],
            Decision::Approve,
        );
        assert!(matches!(r, Err(ReviewError::Http(_))));
        assert_eq!(approve.calls(), 0);
    }

    #[test]
    fn approve_only_calls_publish_and_approve() {
        let server = MockServer::start();
        drafts_mock(&server, json!([]));
        let create = server.mock(|when, then| {
            when.method(POST).path(format!("{MR_PATH}/draft_notes"));
            then.status(201).json_body(json!({"id": 1}));
        });
        server.mock(|when, then| {
            when.method(POST)
                .path(format!("{MR_PATH}/draft_notes/bulk_publish"));
            then.status(204);
        });
        let approve = server.mock(|when, then| {
            when.method(POST).path(format!("{MR_PATH}/approve"));
            then.status(201).json_body(json!({}));
        });
        client(&server)
            .submit(&mr(&server), &meta(), None, &[], Decision::Approve)
            .unwrap();
        assert_eq!(create.calls(), 0);
        approve.assert();
    }
}
