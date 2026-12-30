# GitLab Host, Git Clone and MR Loading Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** From a pasted GitLab MR URL, fetch the MR, update a local clone and return the analysis result. Also send comments and the review decision back to GitLab.

**Architecture:** A new crate `crates/review` (library `review`) holds everything the app needs except the UI: `host` (`HostProvider` trait and the GitLab REST implementation), `secrets` (Keychain behind a trait), `repo` (git CLI clone cache, `GIT_ASKPASS`), `service` (`load_mr`, `submit_review`). It depends on `analysis` and reuses `analysis_cli::git::GitSource` for reading files and diffs. A small binary `call-trail-askpass` reads the token from the Keychain for git.

**Tech Stack:** Rust 2024, `reqwest` (blocking, `json`, default `native-tls` so macOS uses the system trust store including internal CAs), `keyring` (macOS Keychain), `serde`, `thiserror`, `url`, `tempfile` and `httpmock` for tests.

**Spec:** `docs/superpowers/specs/2026-12-04-call-trail-design.md` (sections "Loading an MR", "Comments and submitting", "Host interface"). Shared analysis types: `crates/analysis/src/model.rs`.

## Global Constraints

- The GitLab token is stored only in the macOS Keychain. It never appears in a remote URL, `.git/config`, a file, a log line or an error message.
- Git runs through the `git` CLI. Clones use HTTPS (`http_url_to_repo`), authenticated through `GIT_ASKPASS`, with `GIT_TERMINAL_PROMPT=0` and `-c credential.helper=` so nothing is cached or prompted.
- The cache is one bare repository per project under the app data folder. The user's own working copies are never touched, and nothing is checked out.
- HTTP uses the OS trust store (no custom CA bundle, no option to skip certificate checks).
- Personal access token with `api` scope, sent as the `PRIVATE-TOKEN` header.
- No `unwrap`/`panic!` on data from the network or from git.
- Hosts sit behind `HostProvider`; the pasted URL picks the implementation by matching the configured server URL.

## Review Focus

- A pasted URL with `/diffs`, a trailing slash, a query string or a `#note_1` fragment must parse to the same MR. Test in Task 1.
- A project in nested groups (`group/sub/project`) must be URL-encoded as one path segment in API calls. Test in Task 2.
- Wrong token (401) and no access (403/404) must give distinct, readable errors that do not echo the token. Test in Task 2.
- A retry after a failed `bulk_publish` must not create duplicate draft notes. Test in Task 3.
- A fetch of a force-pushed MR head must succeed and move the cached ref. Test in Task 5.

---

### Task 1: Crate, URL parsing and `HostProvider`

**Files:**
- Create: `crates/review/Cargo.toml`, `crates/review/src/lib.rs`, `crates/review/src/host/mod.rs`, `crates/review/src/host/url.rs`, `crates/review/src/error.rs`

**Interfaces:**
- Produces in `host/mod.rs`:
  - `pub struct MrRef { pub host_url: String, pub project_path: String, pub iid: u64 }`
  - `pub struct DiffRefs { pub base_sha: String, pub start_sha: String, pub head_sha: String }`
  - `pub struct MrMeta { pub title: String, pub author: String, pub source_branch: String, pub target_branch: String, pub web_url: String, pub project_id: u64, pub clone_url: String, pub diff_refs: DiffRefs }` (all `Serialize`, `Deserialize`, `Clone`, `Debug`)
  - `pub enum LineSide { Old, New }`
  - `pub struct LineComment { pub body: String, pub old_path: String, pub new_path: String, pub side: LineSide, pub line: u32 }`
  - `pub enum Decision { Approve, RequestChanges }`
  - `pub trait HostProvider { fn fetch_mr(&self, mr: &MrRef) -> Result<MrMeta, ReviewError>; fn submit(&self, mr: &MrRef, meta: &MrMeta, general: Option<&str>, lines: &[LineComment], decision: Decision) -> Result<(), ReviewError>; }`
- Produces in `error.rs`: `pub enum ReviewError { Url(String), Auth, Forbidden, NotFound, Http(String), Git(String), Keychain(String), Analysis(String), Store(String), Invalid(String) }` implementing `Display`/`Error` with token-free messages.
- Produces in `host/url.rs`: `pub fn parse_mr_url(input: &str, configured_server: &str) -> Result<MrRef, ReviewError>`.

- [ ] **Step 1: Tests** in `host/url.rs`: `parses_plain_mr_url`, `parses_nested_group_project`, `strips_diffs_suffix_query_and_fragment`, `trailing_slash_ok`, `rejects_other_host`, `rejects_non_mr_url`, `rejects_non_numeric_iid`, `server_url_with_path_prefix` (GitLab under `https://h/gitlab`).
- [ ] **Step 2: Run** `cargo test -p review host::url`; fail.
- [ ] **Step 3: Implement** the crate skeleton (add it to the workspace automatically through `crates/*`), the types above and `parse_mr_url` using the `url` crate. Compare scheme and host (case-insensitive) with the configured server; the MR path is everything between the server's path prefix and `/-/merge_requests/<iid>`.
- [ ] **Step 4: Run** the tests; pass. `cargo clippy -p review --all-targets -- -D warnings`.
- [ ] **Step 5: Commit** `feat(review): crate, MR url parsing, HostProvider trait`.

### Task 2: GitLab client: fetch MR and server version

**Files:**
- Create: `crates/review/src/host/gitlab.rs`
- Modify: `crates/review/src/host/mod.rs`

**Interfaces:**
- Consumes: Task 1 types.
- Produces: `pub struct GitLab { ... }` with `pub fn new(server_url: &str, token: &str) -> Result<GitLab, ReviewError>`, `pub fn version(&self) -> Result<(u32, u32), ReviewError>`, `impl HostProvider for GitLab` (`fetch_mr` here; `submit` in Task 3, stubbed with `Err(Invalid("todo"))` until then).

- [ ] **Step 1: Tests** with `httpmock`: `fetch_mr_maps_fields` (checks the request path is `/api/v4/projects/group%2Fsub%2Fproject/merge_requests/482`, header `PRIVATE-TOKEN`, and the mapped `MrMeta`), `server_path_prefix_is_kept`, `unauthorized_maps_to_auth_error`, `forbidden_and_not_found_map_distinctly`, `error_text_never_contains_token`, `version_parses_major_minor` (`{"version":"17.3.1-ee"}`), `missing_diff_refs_is_an_error`.
- [ ] **Step 2: Run** `cargo test -p review host::gitlab`; fail.
- [ ] **Step 3: Implement** with `reqwest::blocking::Client` (timeout 30 s, user agent `call-trail`). Deserialize only the fields used. `diff_refs` is `{base_sha, start_sha, head_sha}`; `clone_url` is `http_url_to_repo` from the project, fetched with `GET /projects/:id` after the MR if the MR payload lacks it.
- [ ] **Step 4: Run** tests, clippy; pass.
- [ ] **Step 5: Commit** `feat(review): GitLab client (MR metadata, version)`.

### Task 3: GitLab comments and review decision

**Files:**
- Modify: `crates/review/src/host/gitlab.rs`

**Interfaces:**
- Consumes: Task 2.
- Produces: the real `HostProvider::submit` for `GitLab`, plus `pub const REQUEST_CHANGES_MIN_VERSION: Option<(u32, u32)> = None;` (set after checking the owner's server; `None` means always use the fallback).

Behaviour: list existing draft notes (`GET .../draft_notes`) and skip any line or general note whose body and position already exist (retry safety); create the rest with `POST .../draft_notes` (line comments carry `position[position_type]=text`, the three shas from `meta.diff_refs`, `old_path`, `new_path`, and `new_line` or `old_line` by side); `POST .../draft_notes/bulk_publish`; then `Approve` calls `POST .../approve`, and `RequestChanges` posts a general note `Changes requested.` (appended to the general comment if there is one, in the same draft batch, before publishing) when the version is below `REQUEST_CHANGES_MIN_VERSION` or the constant is `None`.

- [ ] **Step 1: Tests** with `httpmock`: `submit_creates_drafts_publishes_then_approves` (asserts call order and form fields), `line_comment_on_old_side_sends_old_line`, `retry_skips_existing_drafts`, `request_changes_fallback_adds_note_and_does_not_approve`, `publish_failure_returns_error_and_does_not_approve`, `empty_submit_with_approve_only_calls_approve`.
- [ ] **Step 2: Run** `cargo test -p review host::gitlab`; fail.
- [ ] **Step 3: Implement** `submit` as described. Stop at the first failing call and return its error.
- [ ] **Step 4: Run** tests, clippy; pass.
- [ ] **Step 5: Commit** `feat(review): GitLab draft notes, publish, approve, request-changes fallback`.

### Task 4: Secrets and settings

**Files:**
- Create: `crates/review/src/secrets.rs`, `crates/review/src/settings.rs`

**Interfaces:**
- Produces:
  - `pub trait SecretStore: Send + Sync { fn get(&self, key: &str) -> Result<Option<String>, ReviewError>; fn set(&self, key: &str, value: &str) -> Result<(), ReviewError>; fn delete(&self, key: &str) -> Result<(), ReviewError>; }`
  - `pub struct KeychainStore { service: String }` using `keyring` (service `call-trail`), and `pub struct MemoryStore` for tests.
  - `pub struct Settings { pub server_url: String }` with `pub fn load(dir: &Path) -> Result<Option<Settings>, ReviewError>` and `pub fn save(&self, dir: &Path) -> Result<(), ReviewError>` (JSON file `settings.json` in the app data dir; contains no secret).
  - `pub fn token_key(server_url: &str) -> String` (`gitlab-token:<host>`).

- [ ] **Step 1: Tests:** `memory_store_roundtrip`, `settings_roundtrip_and_missing_file_is_none`, `settings_file_has_no_token_field`, `token_key_is_stable_per_host`. The `KeychainStore` is checked manually (Keychain prompts are not suitable for automated tests).
- [ ] **Step 2: Run** `cargo test -p review secrets settings`; fail.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** tests, clippy; pass. Manual check, recorded in the PR description: store and read a dummy secret with `KeychainStore` in a scratch test run with `--ignored`.
- [ ] **Step 5: Commit** `feat(review): secret store and settings`.

### Task 5: Repo cache, askpass helper, MR fetch

**Files:**
- Create: `crates/review/src/repo.rs`, `crates/review/src/bin/call-trail-askpass.rs`
- Modify: `crates/review/Cargo.toml` (`[[bin]]`)

**Interfaces:**
- Consumes: `analysis_cli::git::GitSource` (read it first: constructor, `diff`, `list_files`, `read_files`).
- Produces:
  - `pub struct RepoCache { root: PathBuf, askpass: Option<Askpass> }` and `pub struct Askpass { pub helper: PathBuf, pub keychain_key: String }`.
  - `pub fn open(&self, host: &str, project_path: &str) -> PathBuf` (bare repo dir, created by `git init --bare` on first use, path built from sanitized components so `..` cannot escape the root).
  - `pub fn fetch_mr(&self, clone_url: &str, project_dir: &Path, iid: u64, target_branch: &str) -> Result<(), ReviewError>` runs `git fetch --force <url> +refs/merge-requests/<iid>/head:refs/call-trail/mr/<iid>/head +refs/heads/<target>:refs/call-trail/target/<target>`.
  - `pub fn git_source(&self, project_dir: &Path) -> GitSource`.
  - Helper binary behavior: argument is git's prompt. A prompt starting with `Username` prints `oauth2`; one starting with `Password` prints the token read from the Keychain entry named by env `CALL_TRAIL_KEYCHAIN_KEY`; otherwise exits 1. Nothing but the answer goes to stdout.

- [ ] **Step 1: Tests** with a local bare repo as the "remote" (`file://`): `fetch_creates_refs_for_mr_head_and_target`, `force_pushed_head_updates_ref`, `project_path_cannot_escape_root` (`../../x`), `fetch_failure_error_contains_no_token`, `git_env_disables_prompts_and_credential_helpers` (inspect the built `Command` through a small `fn git_command(...) -> Command` helper), and for the helper: `askpass_prints_username_for_username_prompt` (runs the built binary).
- [ ] **Step 2: Run** `cargo test -p review repo`; fail.
- [ ] **Step 3: Implement.** The command sets `GIT_ASKPASS`, `CALL_TRAIL_KEYCHAIN_KEY`, `GIT_TERMINAL_PROMPT=0`, `-c credential.helper=`. Capture stderr and redact the clone URL's userinfo from error text.
- [ ] **Step 4: Run** tests, clippy; pass. Manual check against the owner's real server is part of Task 6 step 4.
- [ ] **Step 5: Commit** `feat(review): repo cache, git fetch of MR refs, askpass helper`.

### Task 6: `load_mr` service and CLI

**Files:**
- Create: `crates/review/src/service.rs`, `crates/review/src/bin/call-trail-mr.rs`

**Interfaces:**
- Consumes: Tasks 1-5, `analysis::{analyze, AnalysisInput, default_modules}`.
- Produces:
  - `pub struct MrView { pub mr: MrRef, pub meta: MrMeta, pub analysis: AnalysisResult, pub files: Vec<ChangedFile> }` and `pub struct ChangedFile { pub path: String, pub old_path: Option<String>, pub status: String }` (from `git diff --name-status`).
  - `pub fn load_mr(url: &str, settings: &Settings, secrets: &dyn SecretStore, cache: &RepoCache, host: &dyn HostProvider) -> Result<MrView, ReviewError>`.
  - Binary `call-trail-mr <url>` prints the `MrView` as JSON using the real Keychain and settings.

Behaviour: parse the URL, fetch metadata, fetch refs, run `analyze` with `base = diff_refs.base_sha`, `head = diff_refs.head_sha` and the git diff between them (the commits must exist locally after the fetch; if `base_sha` is missing, fetch it explicitly by sha).

- [ ] **Step 1: Tests** with a fake `HostProvider` returning fixed `MrMeta` whose `clone_url` is a `file://` bare repo built from the `spring-shop` fixture helpers: `load_mr_returns_flows_for_fixture`, `missing_token_gives_auth_error`, `unknown_server_url_is_rejected`, `files_list_matches_diff`.
- [ ] **Step 2: Run** `cargo test -p review service`; fail.
- [ ] **Step 3: Implement** `load_mr` and the binary.
- [ ] **Step 4: Run** `cargo test --workspace`, clippy, `cargo fmt --check`. Manual acceptance on the owner's GitLab: save the server URL and token, run `call-trail-mr <real MR url>`, check the JSON has flows and that no file under the cache dir contains the token (`grep -r <token> <cache>` returns nothing).
- [ ] **Step 5: Commit** `feat(review): load_mr service and call-trail-mr CLI`.

## Execution notes (deviations from this plan)

- `reqwest` 0.13 with the `native-tls` feature (system trust store). `keyring` 4 with its default `v1` API.
- `REQUEST_CHANGES_MIN_VERSION` was not added: `submit` always uses the fallback (a general "Changes requested." note) and never reads the server version. `GitLab::version()` exists for when the real endpoint is wired in.
- `load_mr` takes no `SecretStore`: the token is held by the `HostProvider`, and a missing token is reported by `App` (plan 4).
- Not verified against a real GitLab server: certificates, `GIT_ASKPASS` over HTTPS, draft notes on your server version. See the README for the manual check.
- The token no longer comes only from the Keychain. `credentials.rs` looks, in order, at the token saved in the app, `GITLAB_TOKEN` (and `GITLAB_ACCESS_TOKEN`, skipped when `GITLAB_HOST` names another server) and the `glab` login (`glab config get token --host <host>`). The askpass helper uses the same lookup, taking the server from git's prompt, so `CALL_TRAIL_KEYCHAIN_KEY` is gone.
