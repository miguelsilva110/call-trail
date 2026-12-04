# Go Analysis Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add a Go `LanguageModule` next to the Java one, so Go changes produce methods, links, entry points and flows through the existing `analyze()`.

**Architecture:** `crates/analysis/src/go/` mirrors `java/`: `parse.rs` (tree-sitter-go to plain structs), `index.rs` + `resolve.rs` (type-tracking resolver, implicit interfaces), `entry.rs` (net/http, gqlgen, confluent-kafka-go), `mod.rs` (`GoModule: LanguageModule`). Nothing in `model.rs`, `flows.rs` or `changes.rs` changes.

**Tech Stack:** Rust 2024, `tree-sitter-go` 0.25 (grammar for `tree-sitter` 0.27), rayon.

**Spec:** `docs/superpowers/specs/2026-12-04-call-trail-design.md` (section "Go module"). Plan 1 for the shared types: `docs/superpowers/plans/2026-12-04-java-analysis.md`.

## Global Constraints

- Output types are the ones in `crates/analysis/src/model.rs`. Do not change them.
- No `unwrap`/`panic!` on input data; no recursion that depends on input depth (use an explicit stack, as `java/parse.rs::walk_body` does).
- A link is `Certain` only for a single exact match. Several candidates, lambdas (func literals) and unresolved generics give `Probable`. Calls into types outside the repo give no link.
- Method id format: `<dir>.<Name>` for functions and `<dir>.<Recv>.<Name>` for methods, where `<dir>` is the file's directory relative to the repo root, or the package name when the file is in the root (so `main.go` with `package main` gives `main.Run`). Pointer receivers drop the `*`. Go has no overloads, so no parameter list in the id.
- Display: `Recv.Name` for methods, `Name` for functions.
- A file is a test when its name ends in `_test.go`.
- `LanguageModule::handles` is `path.ends_with(".go")`; vendored files (`vendor/` anywhere in the path) and generated files whose first 5 lines contain `Code generated` and `DO NOT EDIT` are skipped by `graph` and `outline`, except gqlgen resolver files, which are hand-written (`*.resolvers.go`).
- Flow titles: `GET /orders/{id}`, `Mutation.createOrder`, topic string.

## Review Focus

- Method values and func literals passed as arguments (`http.HandleFunc("/x", s.list)`) must still create links or entry points. Test in Task 3.
- Embedded structs (`type A struct{ B }`) promote B's methods: `a.M()` must resolve to `B.M`. Test in Task 2.
- Two packages with the same function name in different directories must not collide. Test in Task 2.
- A deeply nested expression (20,000 chained calls or `+` terms) must not overflow the stack. Test in Task 1.
- A file with syntax errors still yields its parsable functions. Test in Task 1.

---

### Task 1: Go parser

**Files:**
- Modify: `crates/analysis/Cargo.toml` (add `tree-sitter-go = "0.25"`)
- Create: `crates/analysis/src/go/mod.rs` (only `pub mod parse;` for now), `crates/analysis/src/go/parse.rs`
- Modify: `crates/analysis/src/lib.rs` (`pub mod go;`)

**Interfaces:**
- Consumes: `tree_sitter`, `tree_sitter_go::LANGUAGE`.
- Produces in `parse.rs`:
  - `pub struct GoFile { path: String, package: String, dir: String, imports: Vec<GoImport>, structs: Vec<GoStruct>, interfaces: Vec<GoInterface>, funcs: Vec<GoFunc>, is_test: bool }`
  - `pub struct GoImport { alias: Option<String>, path: String }`
  - `pub struct GoStruct { name: String, fields: Vec<GoField>, embedded: Vec<String> }`, `pub struct GoField { name: String, ty: String }` (type text with `*`, `[]`, `&` stripped; package-qualified types keep `pkg.Name`)
  - `pub struct GoInterface { name: String, methods: Vec<String>, embedded: Vec<String> }`
  - `pub struct GoFunc { name: String, recv: Option<GoParam>, params: Vec<GoParam>, locals: Vec<GoParam>, calls: Vec<GoCall>, range: Range, is_literal_call_ctx: bool }` where `GoParam { name: String, ty: String }`; locals come from `:=` with a composite literal, `&T{}`, `new(T)`, `var x T`, and range/assign forms whose type is not written get `ty = ""`.
  - `pub struct GoCall { receiver: GoRecv, name: String, line: u32, in_literal: bool, args: Vec<GoArg> }` with `pub enum GoRecv { None, Ident(String), Selector(Vec<String>), Call(Box<GoCall>), Unknown }` (cap `Call` nesting at 32) and `pub enum GoArg { Ident(String), Selector(Vec<String>, String), String(String), FuncLit, Other }` (a method value `s.list` is `Selector(["s"], "list")`; a string literal keeps its unquoted value).
  - `pub fn parse_go(path: &str, text: &str) -> GoFile`
  - `pub fn func_id(file: &GoFile, f: &GoFunc) -> String`

- [ ] **Step 1: Tests in `go/parse.rs`** named `parses_package_imports_and_structs`, `method_with_pointer_receiver_gets_recv_type`, `records_params_locals_and_calls`, `method_value_and_string_args`, `func_literal_calls_are_flagged_in_literal`, `embedded_struct_and_interface_methods`, `id_for_root_and_nested_dir`, `syntax_error_keeps_parsable_funcs`, `deep_chain_does_not_overflow` (20,000-term `+` and 20,000-call chain on a 2 MiB thread, as in `java/parse.rs`), `garbage_does_not_panic`. `id_for_root_and_nested_dir` asserts `internal/orders/svc.go` with `func (s *Service) Create()` gives `internal/orders.Service.Create` and root `main.go` (`package main`, `func Run()`) gives `main.Run`.
- [ ] **Step 2: Run** `cargo test -p analysis go::` and see the tests fail (stubs `todo!()`).
- [ ] **Step 3: Implement** `parse_go` and `func_id`. Walk bodies with an explicit stack; take the call line from the name node (as Java does); function range is the declaration's 1-based lines excluding the previous line's trailing comment, like `java/parse.rs::range`.
- [ ] **Step 4: Run** the same command; all pass. Then `cargo clippy -p analysis --all-targets -- -D warnings` clean.
- [ ] **Step 5: Commit** `feat(analysis): Go parser`.

### Task 2: Go index and resolver

**Files:**
- Create: `crates/analysis/src/go/index.rs`, `crates/analysis/src/go/resolve.rs`
- Modify: `crates/analysis/src/go/mod.rs`

**Interfaces:**
- Consumes: Task 1 types; `Link`, `Confidence` from `model.rs`.
- Produces:
  - `pub struct GoIndex<'a>` with `pub fn build(files: &'a [GoFile], module_path: Option<&str>) -> GoIndex<'a>`; `module_path` is the `module` line of `go.mod`, used to map an import path to a repo directory (`<module>/internal/x` maps to `internal/x`).
  - `pub fn implementers(&self, iface: (&str /*dir*/, &str /*name*/)) -> Vec<(String, String)>` (structs whose method set, including promoted methods of embedded structs, contains every interface method).
  - `pub fn resolve_go(files: &[GoFile], index: &GoIndex) -> Vec<Link>`.

- [ ] **Step 1: Tests** in `go/resolve.rs`, each parsing small in-memory files: `field_call_resolves_certain`, `param_and_local_call`, `receiver_method_call_without_selector_is_unlinked_only_for_funcs_outside_repo`, `package_qualified_call_uses_import_alias`, `same_function_name_in_two_dirs_does_not_collide`, `interface_one_impl_certain`, `interface_two_impls_probable_each`, `embedded_struct_promotes_method`, `call_in_func_literal_is_probable`, `unknown_external_type_gives_no_link`, `chained_call_is_probable`, `plain_function_call_in_same_package`.
- [ ] **Step 2: Run** `cargo test -p analysis go::resolve` and see them fail.
- [ ] **Step 3: Implement.** Receiver type lookup order: locals, params, receiver name, struct fields of the receiver's struct, then package name via imports. Walk embedded structs for promoted methods. Interface calls fan out through `implementers`: one result is `Certain`, several are `Probable`. `Call` receivers and `in_literal` calls downgrade to `Probable`.
- [ ] **Step 4: Run** tests and clippy as in Task 1; pass.
- [ ] **Step 5: Commit** `feat(analysis): Go index and type-tracking resolver`.

### Task 3: Go entry points

**Files:**
- Create: `crates/analysis/src/go/entry.rs`
- Modify: `crates/analysis/src/go/mod.rs`

**Interfaces:**
- Consumes: Tasks 1-2; `EntryPoint`, `EntryKind` from `model.rs`.
- Produces: `pub fn go_entry_points(files: &[GoFile], index: &GoIndex) -> Vec<EntryPoint>`.

Rules (decided by the owner): HTTP via `http.HandleFunc`, `http.Handle`, `HandleFunc`/`Handle` on a `*http.ServeMux` variable (field or local of type `http.ServeMux`/`*http.ServeMux`), and every method named `ServeHTTP`. Patterns with a Go 1.22 method prefix (`GET /orders/{id}`) split into `EntryKind::Http { verb, path }`; without a prefix verb is `ANY`. `Handle(path, h)` resolves `h` when it is `http.HandlerFunc(f)` or a middleware wrapper call whose argument is a function: the entry method is the innermost named function. gqlgen: every method whose receiver struct is named `queryResolver`, `mutationResolver`, `subscriptionResolver` or ends in `Resolver` and lives in a file named `*.resolvers.go` or a struct that embeds `*Resolver`; title `Query.name`/`Mutation.name`/`Subscription.name` (lower-case first letter of the method, kind from the struct name prefix); `EntryKind::Http` is not reused: add `EntryKind::Graphql { operation: String }` to `model.rs` (the single allowed change; extend the serde tag test). Kafka: a function whose body calls `ReadMessage` or `Poll` on a variable of type `kafka.Consumer`/`*kafka.Consumer` is an entry with `EntryKind::Kafka { topics }`; topics are the string constants of `Subscribe`/`SubscribeTopics` calls in the same function or, if none, in the function that created the consumer; an unresolvable topic gives an empty list and the title `Kafka consumer <FuncName>`. If the loop passes the message to a handler that resolves (`h.handle(msg)`), the handler is also an entry with the same title.

- [ ] **Step 1: Tests** `http_handlefunc_with_method_value`, `http_mux_field_handle_with_pattern_verb`, `http_middleware_wrapped_handler`, `servehttp_method_is_entry`, `gqlgen_resolver_titles`, `kafka_readmessage_loop_with_subscribe_topic`, `kafka_handler_called_from_loop_is_entry`, `kafka_unknown_topic_titles_by_function`, `non_http_handlefunc_ignored` (a `HandleFunc` on an unrelated type).
- [ ] **Step 2: Run** `cargo test -p analysis go::entry`; fail.
- [ ] **Step 3: Implement** `go_entry_points` and the `Graphql` variant. Update the match in `flows.rs` ordering so Graphql sorts after Http and before Kafka (find where `EntryKind` is ranked and add the arm).
- [ ] **Step 4: Run** `cargo test --workspace` and clippy; pass.
- [ ] **Step 5: Commit** `feat(analysis): Go entry points (net/http, gqlgen, confluent-kafka-go)`.

### Task 4: GoModule, pipeline wiring and fixture

**Files:**
- Modify: `crates/analysis/src/go/mod.rs` (`GoModule`), `crates/analysis/src/lib.rs` (`default_modules` returns Java and Go), `crates/analysis/src/module.rs` only if `graph` needs `go.mod` text: `GoModule::graph` finds `go.mod` among the files it is given, so `handles` also returns true for `go.mod`, and `outline` returns `[]` for it.
- Create: `crates/analysis-cli/tests/fixtures/go-shop/` (a repo builder in `tests/go_shop.rs`, as `spring_shop.rs` does), `crates/analysis-cli/tests/go_shop.rs`.

**Interfaces:**
- Consumes: Tasks 1-3.
- Produces: `pub struct GoModule` with `GoModule::new()`, implementing `LanguageModule`.

- [ ] **Step 1: Tests.** In `go/mod.rs`: `outline_ids_and_test_flag`, `handles_go_and_gomod_not_vendor_or_generated`. In `go_shop.rs`: build a git repo with `go.mod` (`module example.com/shop`), `cmd/api/main.go` (mux with `GET /orders/{id}` and `POST /orders`), `internal/orders/service.go` (interface `Store`, `Service` calling it), `internal/store/pg.go` (implements `Store`), `internal/graph/schema.resolvers.go` (`mutationResolver.CreateOrder`), `internal/consumer/consumer.go` (kafka `ReadMessage` loop). Two commits change `Service.Create` and `pg.Save`. Run the CLI. Assert the changes, that the flows are titled `POST /orders` and `Mutation.createOrder` in that order, that the `POST /orders` chain is `main handler -> Service.Create`, and that the `Store` call has `Certain` confidence with one implementation. Also a mixed repo test: one Java and one Go change in the same MR yield flows for both with no id collision.
- [ ] **Step 2: Run** `cargo test --workspace`; fail.
- [ ] **Step 3: Implement** `GoModule` (rayon-parse, build index with `go.mod`'s module path, `resolve_go`, `go_entry_points`, skip vendor/generated) and add it to `default_modules`.
- [ ] **Step 4: Run** `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --check`; all pass. Time the 3,000-file perf test; it must still finish under 3 s in release.
- [ ] **Step 5: Commit** `feat(analysis): GoModule wired into analyze, go-shop fixture`.

## Execution notes (deviations from this plan)

- `GoFunc.is_literal_call_ctx` was dropped. Locals are `GoLocal { name, ty, from_call }`: when a local is initialised by a call (`s := orders.NewService()`), its type comes from that function's return type (`GoFunc.ret`).
- `GoArg` gained `Call` (a call used as an argument, for `http.HandlerFunc(h)` and middleware) and `Strings` (a `[]string{...}` literal). `GoFile` gained `consts` (package-level string constants, used for Kafka topics).
- `EntryKind::Graphql { operation }` was added. It ranks with HTTP when flows are ordered.
- When a Kafka loop passes each message to a function that resolves, only that function is the entry point (the loop and handler would otherwise make two identical flows). The loop function is the entry only when no handler resolves.
- Unspecified HTTP verbs use `ALL`, as the Java module does, so a Go pattern without a method is titled `ALL /path`.
- Not done: nested `go.mod` files (only the root one gives the module path), and links through method values passed as arguments (they only create entry points).
