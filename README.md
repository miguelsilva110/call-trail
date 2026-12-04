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

Rust (stable, 2024 edition), Node 20+, and `git` on the path. macOS is the supported platform (Keychain, system certificate store).

## Run

```sh
npm --prefix ui install
cargo build --workspace            # also builds the call-trail-askpass helper next to the app
npm --prefix ui run dev &          # the debug app loads http://localhost:1420
cargo run -p call-trail-app
```

On the start screen, open **Settings**, enter the GitLab server URL and a personal access token with the `api` scope, then paste a merge request link. The token is stored in the macOS Keychain. The settings file, the review database and the repository cache live in the app data folder (`~/Library/Application Support/dev.miguelsilva.calltrail`).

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
