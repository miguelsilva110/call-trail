# call-trail

A desktop app for reviewing GitLab merge requests and GitHub pull requests by execution flow instead of file by file.

## Problem

In a review with many changes, the reviewer jumps between files to understand what changed, and cannot see the unchanged code around a change (its callers, what it calls, the entry point) to confirm it is correct.

## Decisions

### Stack

- Tauri app: Rust backend, web UI.
- The Rust backend handles git, the GitLab/GitHub APIs and the code analysis. The owner wants to learn Rust, so most logic lives there.
- The UI is Svelte with CodeMirror 6 for highlighted code and diffs.
- Git operations run the `git` command-line tool. Clones use HTTPS, authenticated with the token from the Keychain through `GIT_ASKPASS`.
- Review marks and pending comments are stored in a local SQLite file.
- Design doc: `docs/superpowers/specs/2026-12-04-call-trail-design.md`.
- The analysis outputs plain data (flows, code blocks, links), independent of the UI, so other front ends can reuse it.

### Language support

- First targets: Java/Spring and Go. No Lombok or Kotlin.
- Entry points are recognized by annotations: `@RestController`, `@Controller`, `@GetMapping`/`@PostMapping`/`@RequestMapping` etc., `@KafkaListener`, `@RabbitListener`, `@EventListener`, `@Scheduled`.
- Dependency injection through interfaces is resolved by type.
- Call resolution: tree-sitter in Rust with type tracking (declared types of locals, parameters and fields, imports, `implements`). Uncertain links are marked "probable". The resolver sits behind an interface so an exact mode (Eclipse JDT language server) can be added later.
- Other languages/frameworks are added later as separate modules behind the same analysis interface.

### What the app does

1. The user pastes an MR/PR link.
2. The app fetches the branch into a local clone (full repo access is required, the diff alone is not enough).
3. It finds the changed methods.
4. It follows calls up to entry points and down to what the changed code calls.
5. It groups related changes into flows.
6. Each flow is shown as a sequence of code blocks: entry point → code in between → changed method → its other callers. Changed lines show as a diff; unchanged code shows as read-only code.
7. A file tree sits on one side.

### Review loop

- Changes are ordered by flow. The user presses **Reviewed and next** (or **Skip**) until every change is covered. A progress bar shows how many are left.
- One mark per change: **Reviewed**. No separate "accept"; problems are raised with comments, and the final approve / request changes covers acceptance.
- Marks are stored locally and tied to the change's content, not its position. After the author pushes again, untouched changes stay Reviewed; edited and new changes come back as unreviewed.
- When nothing is left, the app offers to submit the review (approve or request changes) with the pending comments.

### Comments

- General comments on the MR/PR.
- Line comments on changed lines only (both GitLab and GitHub support this directly).
- Comments are held as a pending review and submitted together, like the websites do.

### Hosts

- First: self-hosted GitLab. The user enters the server URL and a personal access token with the `api` scope.
- The token is stored in the macOS Keychain, never in a file.
- The app trusts the certificates the OS trusts (company servers often use an internal CA).
- All host-specific code sits behind one interface: fetch MR/PR, list changes, post comments, submit review. The pasted URL selects the implementation.
- Must eventually support: self-hosted GitLab, gitlab.com, github.com, GitHub Enterprise.

### AI

- The app works fully without AI (static analysis only, with less functionality). AI is switched on in settings.
- Providers sit behind one interface: send a request (e.g. "order these flows", "draft this comment") with the flow code, get text back.
- Command-line agents, using the existing login, no API key:
  - Kiro (company-approved; AWS account)
  - OpenCode (through its local server; can use Claude without an API key)
  - Claude Code (Claude subscription)
  - GitHub Copilot CLI
- API-key providers:
  - OpenAI-compatible (OpenAI, Ollama, LM Studio, LiteLLM, Azure OpenAI)
  - Anthropic
  - AWS Bedrock
- Order: Kiro → OpenCode and Claude Code → API-key providers → Copilot.
- If a provider is missing or not logged in, AI features turn off and the review still works.
- Only the code of the flows in the MR is sent, never the whole repo. Settings show which provider receives it.
- Agent CLIs are started in read-only / no-tools mode wherever the tool supports it.
- Not yet verified: each CLI's current non-interactive mode. Check when designing each provider.
- What AI adds:
  - Naming each flow and writing a short description (e.g. "Create order: POST /orders → OrderService.create → saves and publishes OrderCreated").
  - Linking calls static analysis misses: events published and handled elsewhere, `@Async`, beans chosen by config.
  - Pointing out what to look at closely (removed null check, moved transaction boundary).
  - Drafting a comment from a short note; the user edits it before posting.

## Later

- Suggested changes: a `suggestion` code block inside a line comment, which the author applies with one click (GitLab and GitHub both support it).
- gitlab.com, github.com and GitHub Enterprise hosts.
- More languages and frameworks beyond Java/Spring.
- AI review button for the whole MR.
- Tell the AI what you dislike in a piece of code and have it suggest an alternative.
- Show who changed that part of the code before, and when (git blame/history).
- Local model AI (Ollama / LM Studio through the OpenAI-compatible provider).

## Next steps

- [x] Lay out the approaches for building the app and pick one.
- [x] Write the design doc and get it approved.
- [x] Decide the UI/UX and add it to the design doc.
- [x] Write the implementation plan.

## Plans

Plans live in `docs/superpowers/plans/`:

- [x] `2026-12-04-java-analysis.md` (PR #1)
- [x] `2026-12-04-go-analysis.md`, `2026-12-04-gitlab-and-git.md`, `2026-12-04-tauri-app.md` (one PR)
- [ ] AI providers (plan 5, not written yet)

See `README.md` for how to run the app and the checks.
