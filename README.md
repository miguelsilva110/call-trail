# call-trail

Review GitLab merge requests by execution flow instead of file by file. See `AGENTS.md` for the decisions and `docs/superpowers/specs/2026-12-04-call-trail-design.md` for the design.

## Layout

| Path | What it is |
|---|---|
| `crates/analysis` | Java/Spring and Go analysis: changes, call links, entry points, flows. Plain data out. |
| `crates/analysis-cli` | `call-trail-analyze --repo <dir> --base <sha> --head <sha>` prints the analysis as JSON. |
| `crates/review` | GitLab client, git clone cache, Keychain, SQLite store, review logic. |
| `src-tauri` | The Tauri app shell: one command per `review::app::App` method. |
| `ui` | Svelte 5 + CodeMirror 6 front end. |

## Prerequisites

Rust (stable, 2024 edition), Node 20+, and `git` on the path. macOS is the platform tested so far. The code avoids macOS-only paths: the token store is the system keychain through the `keyring` crate (Secret Service on Linux, Credential Manager on Windows) and HTTPS uses the system certificate store. Linux needs the Tauri system libraries (webkit2gtk) to build the window.

## Run

```sh
npm --prefix ui install
cargo build --workspace            # also builds the call-trail-askpass helper next to the app
npm --prefix ui run dev &          # the debug app loads http://localhost:1420
cargo run -p call-trail-app
```

On the start screen, open **Settings** and enter the GitLab server URL, then paste a merge request link. The token is found in this order: a token saved in the app (kept in the system keychain), the `GITLAB_TOKEN` environment variable, then your `glab` login (`glab config get token --host <server>`). If you already use `glab` you do not need to paste anything. A pasted token needs the `api` scope. The settings file, the review database and the repository cache live in the app data folder (`~/Library/Application Support/dev.miguelsilva.calltrail`).

`call-trail-askpass` must sit in the same folder as the app binary. Git runs it to get the token from the Keychain, so the token never reaches a file or a remote URL.

## Checks

```sh
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
npm --prefix ui run check && npm --prefix ui test && npm --prefix ui run build
```

If you change a serialized Rust type, run `UPDATE_SAMPLE=1 cargo test -p call-trail-app --test sample` and update `ui/src/lib/types.ts` to match.

## Not covered by automated tests

- Talking to a real GitLab server (certificates, the token, `GIT_ASKPASS` against HTTPS): try `cargo run -p review --bin call-trail-mr -- <merge request url>` after saving settings in the app.
- The Keychain: `cargo test -p review -- --ignored keychain` (may show a macOS prompt).
- How the window looks. The UI is tested with jsdom, not a real browser.
