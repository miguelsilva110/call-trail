# call-trail design

Date: 2026-12-04
Status: approved by owner on 2026-12-04, including the UI section

## Intent

call-trail is a desktop app for reviewing GitLab merge requests (and later GitHub pull requests) by execution flow instead of file by file.

In a review with many changes, the reviewer jumps between files to rebuild the picture, and cannot see the unchanged code around a change (its callers, what it calls, the entry point) to confirm it is correct. call-trail puts related changes together and shows that surrounding code inline, in the order a request would run through it.

The owner is the first user. He also wants to learn Rust, so most logic lives in the Rust backend.

## Goals

- Paste a self-hosted GitLab MR link and get the MR's changes grouped into flows.
- For each changed Java method or Go function, show the path from its entry point (controller, listener, scheduler) down to the change, plus what the change calls and its other callers.
- Walk the changes with **Next**, mark each one **Reviewed**, and see progress.
- Keep Reviewed marks across new pushes when a change's content did not change.
- Write general comments and line comments on changed lines, held as a pending review and submitted together with approve or request changes.
- Work fully without AI. When an AI provider is switched on, use it to name and describe flows, suggest links static analysis missed, point out risky edits, and draft comments.

## Non-goals (first version)

- Hosts other than self-hosted GitLab (gitlab.com, github.com, GitHub Enterprise come later behind the same interface).
- Languages other than Java/Spring and Go. Lombok and Kotlin are not supported (the target repos use neither).
- Comments on unchanged lines.
- Suggested changes (`suggestion` blocks), AI review of the whole MR, git blame history. These are in the Later list in `AGENTS.md`.
- Editing code or pushing commits.
- Builds: the app never runs Maven or Gradle.

## Anti-goals

These would make the app a failure even if it technically works:

- Sending the whole repo, or anything beyond the code of the MR's flows, to an AI provider.
- Storing the GitLab token anywhere except the macOS Keychain (not in `.git/config`, a remote URL or any file).
- Presenting a guessed call link as certain. Links the resolver is not sure of must look different.
- Losing Reviewed marks for changes the author did not touch, or keeping them on changes the author did edit.
- The review breaking when AI is off, missing or logged out.
- Being slower to use than the GitLab web page for a normal MR. Analysis of a typical MR should finish in seconds, not minutes.

## Constraints

- macOS first (Keychain, OS certificate store). Tauri keeps other platforms possible.
- Self-hosted GitLab, often behind an internal CA. HTTPS must use the OS trust store.
- Personal access token with `api` scope.
- No JVM or Java build required on the reviewer's machine.

## Approaches considered

### App shape

- **OpenCode Desktop plugin.** Least to build (file tree, AI and repo access come with OpenCode), but the GUI plugin API is experimental, it only works for OpenCode users, and the layout is limited to a side panel.
- **Tauri app (picked).** Rust backend plus web UI. Standalone, full control of the layout, and the owner learns Rust. Most work to build.
- **Pure Rust GUI (egui, Iced, Slint).** Ruled out: their code view, diff and highlighting widgets are immature.

### Call resolution (which method a Java call goes to)

- **A. tree-sitter in Rust with type tracking (picked).** Rust parses every Java file, builds a table of classes, fields, methods, imports and `implements`, and resolves calls through declared types. All Rust, no JVM, fast, no build needed. Weak on overloads with the same argument count, `var`, long call chains, lambdas and generics; those links are shown as "probable".
- **B. Bundled Java helper with JavaParser's symbol solver.** More exact inside the repo, but adds a second program in another language and needs a JVM and dependency jars for library types.
- **C. Eclipse JDT language server.** Most exact, with a built-in call hierarchy, but about 50 MB, needs JDK 21, and must import the Maven/Gradle project (downloading dependencies) for each MR, which can take minutes.

A was picked because it keeps the work in Rust and Java declares most types explicitly. The resolver sits behind one interface so C can be added later as an "exact mode" if A's guesses are wrong too often.

## Decided design

### Architecture

```
Tauri app
├── UI (Svelte + CodeMirror)          flow view, file tree, comments, settings
└── Rust backend
    ├── host      HostProvider trait   GitLab self-hosted (first)
    ├── repo      runs the git CLI     clone cache, fetch MR refs, read files at a commit
    ├── analysis  Analyzer trait       Java/Spring module and Go module (first)
    │   ├── parse     tree-sitter-java, tree-sitter-go
    │   ├── index     classes, fields, methods, imports, implements, annotations
    │   ├── resolve   Resolver trait   type-tracking resolver (first)
    │   └── flows     changed methods → call graph → flows
    ├── review    SQLite               Reviewed marks, pending comments
    ├── ai        AiProvider trait     CLI agents and API-key providers
    └── secrets   macOS Keychain       tokens and API keys
```

The UI talks to the backend through Tauri commands only. The analysis output is plain serializable data (flows, code blocks, links), with no UI types, so other front ends can reuse it.

### Stack calls

- UI: Svelte with CodeMirror 6 (its merge view shows diffs).
- Git: the backend runs the `git` command-line tool and clones over HTTPS (`http_url_to_repo`). It authenticates with the GitLab token through `GIT_ASKPASS`: git calls a small helper that reads the token from the Keychain and prints it. The token is never written to the remote URL or `.git/config`.
- Local storage: one SQLite file in the app data folder.
- HTTP: a Rust client configured to use the OS certificate store.

### Loading an MR

1. The user pastes an MR URL. The URL's host picks the `HostProvider`; for the first version that is GitLab, matched against the server URL in settings.
2. The GitLab provider fetches the MR metadata, including `diff_refs` (base, start and head commits), and the list of changed files.
3. The repo module keeps one cached clone per project in the app data folder. It fetches `refs/merge-requests/<iid>/head` and the target branch. Files are read with `git show <sha>:<path>`, so nothing is checked out and the user's own working copies are never touched.
4. The analysis runs on the head commit, and on the base commit for the files the MR changed.

### Finding changed methods

- tree-sitter parses the changed files at base and head.
- Each diff hunk is mapped to the method (or constructor) that contains it on the head side, or on the base side for deletions.
- A changed method is one **change**: the unit the user reviews, marks and walks with Next. A method that was added or deleted is also a change.
- Every other diff hunk is also a change, so nothing in the MR can be skipped. This covers edits outside methods (fields, imports, class-level annotations, enum constants) and non-source files (`application.yml`, SQL migrations, `pom.xml`, `go.mod`, resources). These **hunk changes** show as a plain diff and are marked by a hash of the hunk's content.
- Changed test methods are changes too.

### Resolving calls (approach A)

- The index holds, per class: package, imports, fields with declared types, methods with parameter types and annotations, `extends`, `implements`.
- For a call `x.m(args)`, the resolver finds the type of `x` from a local variable, parameter or field declaration (in that order), maps it to a class through imports and the same package, and matches `m` by name and argument count, walking up `extends`.
- If the type is an interface, the call links to every implementing class in the repo. With exactly one implementation, the link is certain; with several, each is "probable".
- Calls without a receiver (`m(args)`, `this.m`) resolve inside the class and its superclasses.
- Each link has a confidence: **certain** (single exact match) or **probable** (overloads with the same argument count, several implementations, `var`, chained calls, lambdas, unresolved generics). Calls into types outside the repo are dropped.

### Entry points

A method is an entry point when it or its class carries a Spring entry annotation: `@RestController`/`@Controller` with `@GetMapping`, `@PostMapping`, `@PutMapping`, `@DeleteMapping`, `@PatchMapping`, `@RequestMapping`; `@KafkaListener`; `@RabbitListener`; `@EventListener`; `@Scheduled`. For HTTP endpoints the flow title shows the method and path, combining class- and method-level mappings.

### Go module

- tree-sitter-go parses the files; the index holds packages, imports, structs with field types, functions, and methods with their receiver type.
- Calls resolve through declared types of locals, parameters, fields and receivers, and through package imports, as in the Java module.
- Go interfaces are implemented implicitly. A call on an interface links to every struct in the repo whose method set matches; one match is certain, several are probable.
- Entry points are found from registration calls and library interfaces, since Go has no annotations:
  - **HTTP (`net/http`):** the handler passed to `http.HandleFunc`, `http.Handle`, or `HandleFunc`/`Handle` on a `*http.ServeMux`, and `ServeHTTP` methods. The flow title is the route pattern, including Go 1.22 method patterns such as `GET /orders/{id}`. A handler wrapped in middleware is matched through the wrapped function.
  - **GraphQL (gqlgen):** methods on the generated resolver types (`queryResolver`, `mutationResolver`, `subscriptionResolver` and field resolvers). The flow title is the operation, e.g. `Mutation.createOrder`.
  - **Kafka (confluent-kafka-go, which wraps the C library librdkafka):** the function that loops on `ReadMessage` or `Poll` on a `*kafka.Consumer`, and the handler it passes each message to when that call resolves. The flow title is the topic given to `Subscribe`/`SubscribeTopics` when it is a string constant.

### Building flows

- From each change, walk callers upward until reaching entry points (or a method with no callers), and walk callees downward from the change.
- There is one flow per entry point: the paths from that entry point to every change it reaches.
- A change reached from several entry points appears in each of those flows but counts once in the progress bar. Once it is Reviewed, it shows collapsed in later flows and **Reviewed and next** skips it.
- A flow is shown as a sequence of code blocks: entry point → methods in between → changed method → what it calls → its other callers.
- Changed code shows as a diff; unchanged code shows as read-only code. Each block names its file and line range, and probable links are visibly marked.
- Changes with no path to an entry point form their own flows, titled by the changed method.
- After the flows come two groups: **Tests** (changed test methods) and **Other changes** (hunk changes, grouped by file).
- Without AI, flows are ordered by entry point (HTTP first, then listeners, then schedulers), then by file path. With AI on, the AI may reorder and name them.

### Review loop

- **Reviewed and next** marks the current change Reviewed and moves to the next unreviewed change in flow order. **Skip** moves on without marking it. A progress bar shows reviewed / total changes.
- One mark per change: **Reviewed**. Problems are raised with comments; approve / request changes at the end covers acceptance.
- Marks are stored in SQLite, keyed by project, MR and a hash of the change's content (the method's base and head text with whitespace normalised). After a new push, a change with the same hash stays Reviewed; edited and new changes come back unreviewed.
- When every change is Reviewed, the app offers to submit the review.
- A file tree on one side lists the MR's changed files; selecting a file lists its changes and jumps to them.

### Comments and submitting

- General comments on the MR, and line comments on lines that are part of the diff.
- Comments are held as a pending review, locally in SQLite until submitted, so nothing is lost if the app closes.
- Submitting creates the pending comments as GitLab draft notes (`draft_notes`) and publishes them together (`bulk_publish`), so the author gets one notification, as with the website's pending review. It then approves or requests changes.
- "Request changes" is recent in GitLab, and the server may not support it over REST. The provider reads the server version (`/api/v4/version`) and, when request changes is not available, posts the comments plus a general note saying changes are requested.

### Host interface

`HostProvider` covers: parse an MR/PR URL, fetch metadata and diff refs, list changed files and hunks, post general and line comments, approve, request changes. The GitLab implementation uses the REST API v4 with a personal access token from the Keychain. The settings page holds the server URL and the token.

### AI

- Off by default. The app works fully without it.
- `AiProvider` takes a request (task plus the flow code) and returns text. Tasks: name and describe flows, order flows, suggest missed links (events, `@Async`, beans chosen by config), point out what to look at closely, draft a comment from a short note.
- AI-suggested links are shown as probable and labelled as coming from AI.
- Only the code of the MR's flows is sent. Settings show which provider receives it.
- Providers, in build order: Kiro CLI → OpenCode (local server) and Claude Code → OpenAI-compatible, Anthropic, AWS Bedrock → GitHub Copilot CLI.
- CLI agents are started non-interactively in read-only / no-tools mode where the tool supports it. Each CLI's current non-interactive mode is checked when its provider is built.
- If a provider is missing or not logged in, AI features turn off with a notice and the review continues.
- API keys go in the Keychain.

### UI

Layout picked by the owner from three mockups (stacked flow, call path on top, call tree). The owner picked **call path on top**: one block at a time, with the path as a row of chips.

```
┌──────────────────────────────────────────────────────────────────────────┐
│ !482 Publish OrderCreated   4 / 10 ▓▓▓▓░░░░  [Skip] [Reviewed ▸] [Comments (3)] [Submit…] │
├───────────────┬──────────────────────────────────────────────────────────┤
│ Flows | Files │ POST /orders → OrderController.create → OrderService.create ● │
│ POST /orders  │   → KafkaEventPublisher.publish ?   · also called by BulkImportJob.run │
│ PUT /orders/… ├──────────────────────────────────────────────────────────┤
│ @KafkaListen… │ OrderService.create · changed          OrderService.java:58–72 │
│ Tests (2)     │   Order order = repo.save(mapper.toEntity(req));          │
│ Other (3)     │ + events.publish(new OrderCreated(order.id()));            │
│               │ - if (req.customer() == null) throw ...;                   │
└───────────────┴──────────────────────────────────────────────────────────┘
```

Decided by the owner:

- **Top bar:** MR title, progress bar, **Skip**, **Reviewed and next**, comments, **Submit**.
- **Sidebar:** the flows in order, then Tests and Other changes; a switch shows the file tree of changed files instead.
- **Call path:** a row of chips, one per method in the flow, in call order. Changed methods carry a dot, probable links a "?", and other callers of the selected change are listed at the end of the row.
- **Code area:** the selected chip's code fills the rest of the screen, as a diff for changed methods and read-only code otherwise. Hunk changes show as a plain diff with no chip row.
- **Reviewed and next** jumps to the next unreviewed change; the unchanged methods in the path stay one click away in the chip row.

Proposed in the conversation, not objected to (builder's defaults):

- In the selected method, the line that calls the next chip is highlighted; clicking it opens that chip.
- **Start screen:** a field to paste the MR link, and recently opened MRs below it.
- **Line comments:** a gutter button on changed lines only opens a comment box under the line.
- **Comments panel:** lists pending comments (click to jump to the line) and holds the general MR comment.
- **Submit dialog:** pending comments, the general comment, **Approve** and **Request changes**.
- **Keyboard:** `r` Reviewed and next, `s` Skip, `c` comment on the selected line, left/right arrows move between chips.
- **Theme:** follows the macOS light/dark setting.
- **AI on:** flow names and descriptions in the sidebar and above the chip row; spots worth a closer look as a gutter marker; AI-suggested links as chips labelled "AI".

## Left to the builder

- Module, crate and file layout inside `src-tauri`, and the Svelte component structure.
- The exact SQLite schema and migrations.
- The hashing and whitespace normalisation details for change content.
- How the call graph is cached between MR loads, if at all.
- Visual design of the flow view, within the layout described above.
- Test fixtures: a small sample Spring repo with controllers, services, interfaces and listeners is expected for analysis tests.
- Error messages and retry behaviour for network and git failures.
