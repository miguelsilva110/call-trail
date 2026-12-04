# Java Analysis Library and CLI Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Rust library that takes a local git repo and two commits and returns the MR's changes and flows as plain data, plus a CLI that prints that data as JSON.

**Architecture:** A Cargo workspace with two crates. `crates/analysis` holds the language-neutral pipeline (diff parsing, change detection, flow building) and a Java/Spring module behind a `LanguageModule` trait; inside it, call resolution sits behind a `Resolver` trait. `crates/analysis-cli` reads the repo through the `git` CLI (`diff`, `ls-tree`, `cat-file --batch`) and prints the result. Later plans add the Go module behind `LanguageModule`, and the Tauri app reuses `crates/analysis` unchanged.

**Tech Stack:** Rust 1.96 (edition 2024), tree-sitter 0.27, tree-sitter-java 0.23, serde/serde_json, sha2 + hex, thiserror, rayon, clap 4 (CLI), tempfile (tests).

**Spec:** `docs/superpowers/specs/2026-12-04-call-trail-design.md` (sections "Finding changed methods", "Resolving calls", "Entry points", "Building flows").

## Global Constraints

- No JVM, Maven or Gradle. The analysed repo is never built.
- Git is used only through the `git` CLI, with read-only commands (`diff`, `ls-tree`, `cat-file`). Nothing is checked out and the repo is never modified.
- The analysis output is plain serializable data (serde `Serialize` + `Deserialize`), with no UI types.
- Calls into types outside the repo are dropped. A link the resolver is not sure of is `Probable`, never `Certain`.
- No Lombok or Kotlin support.
- Line numbers are 1-based and ranges are inclusive.
- Analysis of a typical MR must finish in seconds.
- Library code returns `Result<_, AnalysisError>`; no `unwrap()`/`panic!` on input data.

## Review Focus

1. **The author pushes again and an untouched change moves down the file.** Its `ChangeId` must stay the same, or Reviewed marks are lost. Test: Task 3, `id_survives_line_shift`.
2. **A Java file with a syntax error** (half-written code, or syntax tree-sitter doesn't know). The analysis must not panic. Methods it can parse are still found, and lines it can't place become hunk changes. Tests: Task 2, `syntax_error_keeps_parsable_methods`; Task 3, `broken_java_falls_back_to_hunk_changes`.
3. **Recursion and call cycles** (`a → b → a`, a method calling itself). Flow building must terminate, with no method twice in a chain. Tests: Task 6, `cycle_terminates` and `cycle_without_outside_caller_is_orphan`.
4. **Renamed files, and paths with spaces or non-ASCII characters.** The change keeps the new path and the base text is read from the old path. Tests: Task 1, `rename_with_edits` and `path_with_spaces_and_unicode`; Task 7, `git_source_reads_unusual_paths`.
5. **A large repo** (thousands of Java files). The whole analysis must finish in seconds. Test: Task 7, `perf_3000_files` (release build, ignored by default).

---

## File Structure

```
Cargo.toml                                 workspace: members = crates/*
.gitignore                                 + target/
crates/analysis/
  Cargo.toml
  src/lib.rs            analyze(), default_modules(), re-exports
  src/error.rs          AnalysisError
  src/model.rs          all output types
  src/diff.rs           unified diff parser
  src/source.rs         Source trait, MemorySource
  src/module.rs         LanguageModule trait, ModuleGraph
  src/hash.rs           whitespace normalisation, change ids
  src/changes.rs        diffs + method outlines → changes
  src/flows.rs          changes + links + entry points → flows
  src/java/mod.rs       JavaModule (implements LanguageModule)
  src/java/parse.rs     tree-sitter → JavaFile
  src/java/index.rs     type table over all JavaFiles
  src/java/resolve.rs   Resolver trait, TypeTrackingResolver
  src/java/entry.rs     Spring entry points
  tests/perf.rs         ignored performance test
crates/analysis-cli/
  Cargo.toml            [[bin]] name = "call-trail-analyze"
  src/main.rs           clap args, prints JSON
  src/git.rs            GitSource
  tests/common/mod.rs   builds a temp git repo from a fixture
  tests/spring_shop.rs  end-to-end test
fixtures/spring-shop/base/…   sample Spring repo, first commit
fixtures/spring-shop/head/…   same repo, second commit
```

---

### Task 1: Workspace, output model and diff parser

**Files:**
- Create: `Cargo.toml`, `crates/analysis/Cargo.toml`, `crates/analysis/src/{lib,error,model,diff}.rs`
- Modify: `.gitignore` (append `target/`)
- Test: unit tests in `crates/analysis/src/diff.rs`

**Interfaces:**
- Produces (`model.rs`, all `#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]`, enums `#[serde(tag = "type", rename_all = "snake_case")]`):

```rust
pub type MethodId = String;  // "com.acme.shop.order.OrderServiceImpl#create(CreateOrder)"; constructors use "<init>"
pub type ChangeId = String;  // lowercase hex sha256

pub struct LineRange { pub start: u32, pub end: u32 }
pub struct MethodInfo { pub id: MethodId, pub display: String /* "OrderServiceImpl.create" */,
                        pub path: String, pub range: LineRange, pub is_test: bool }
pub enum Confidence { Certain, Probable }
pub struct Link { pub from: MethodId, pub to: MethodId, pub line: u32 /* call line in `from`, head side */,
                  pub confidence: Confidence }
pub enum EntryKind { Http { verb: String, path: String }, Kafka { topics: Vec<String> },
                     Rabbit { queues: Vec<String> }, Event { event_type: String }, Scheduled }
pub struct EntryPoint { pub method: MethodId, pub kind: EntryKind, pub title: String }
pub enum DiffLine { Context { text: String }, Added { text: String }, Removed { text: String } }
pub struct Hunk { pub old_start: u32, pub old_lines: u32, pub new_start: u32, pub new_lines: u32,
                  pub lines: Vec<DiffLine> }
pub enum ChangeStatus { Added, Deleted, Modified }
pub enum ChangeKind { Method { method: MethodId, display: String, status: ChangeStatus, is_test: bool },
                      Hunk { binary: bool } }
pub struct Change { pub id: ChangeId, pub kind: ChangeKind, pub path: String, pub old_path: Option<String>,
                    pub base: Option<LineRange>, pub head: Option<LineRange>, pub hunks: Vec<Hunk> }
pub struct Step { pub method: MethodId, pub via: Option<Confidence> /* link from previous step */,
                  pub call_line: Option<u32> /* line in previous step's method */ }
pub struct FlowPath { pub change: ChangeId, pub chain: Vec<Step> /* entry … changed method */,
                      pub callees: Vec<Step>, pub other_callers: Vec<MethodId> }
pub enum FlowKind { Entry, Orphan, Tests, Other }
pub struct Flow { pub id: String, pub kind: FlowKind, pub title: String, pub entry: Option<EntryPoint>,
                  pub paths: Vec<FlowPath>, pub changes: Vec<ChangeId> /* display order */ }
pub struct AnalysisResult { pub base: String, pub head: String,
                            pub methods: BTreeMap<MethodId, MethodInfo>, pub changes: Vec<Change>,
                            pub links: Vec<Link>, pub flows: Vec<Flow> }
```

- Produces (`diff.rs`, `error.rs`):

```rust
pub struct FileDiff { pub old_path: Option<String> /* None = /dev/null */, pub new_path: Option<String>,
                      pub binary: bool, pub hunks: Vec<Hunk> }
impl FileDiff { pub fn path(&self) -> &str /* new_path, else old_path */ }
impl Hunk { pub fn added(&self) -> Vec<(u32, &str)> /* (new line, text) */;
            pub fn removed(&self) -> Vec<(u32, &str)> /* (old line, text) */ }
pub fn parse_unified(text: &str) -> Result<Vec<FileDiff>, AnalysisError>;

#[derive(Debug, thiserror::Error)]
pub enum AnalysisError { #[error("diff line {line}: {message}")] Diff { line: usize, message: String },
                         #[error("source: {0}")] Source(String) }
```

- [ ] **Step 1: Create the workspace.** Root `Cargo.toml` with `[workspace] members = ["crates/*"]`, `resolver = "3"`. In `crates/analysis` run `cargo add serde --features derive`, `cargo add serde_json sha2 hex thiserror rayon tree-sitter@0.27 tree-sitter-java@0.23`. Append `target/` to `.gitignore`. Write `model.rs` and `error.rs` as above.

- [ ] **Step 2: Write the failing diff tests** in `diff.rs`:

```rust
#[test] fn modified_file() {          // "diff --git a/A.java b/A.java\n--- a/A.java\n+++ b/A.java\n@@ -10,3 +10,4 @@ class A\n ctx\n-old\n+new1\n+new2\n ctx\n"
    // one FileDiff, old_path == new_path == Some("A.java"), binary false
    // hunk old_start 10, old_lines 3, new_start 10, new_lines 4
    // added() == [(11, "new1"), (12, "new2")], removed() == [(11, "old")]
}
#[test] fn new_and_deleted_files()    // "--- /dev/null" → old_path None; "+++ /dev/null" → new_path None
#[test] fn rename_with_edits()        // "rename from src/Old.java\nrename to src/New.java" + hunk → old_path "src/Old.java", new_path "src/New.java", 1 hunk
#[test] fn pure_rename_has_no_hunks() // "similarity index 100%\nrename from …\nrename to …" → hunks empty
#[test] fn binary_file()              // "Binary files a/logo.png and b/logo.png differ" → binary true, path "logo.png"
#[test] fn path_with_spaces_and_unicode() // "+++ b/src/main/resources/mensagens pt é.properties" → new_path exactly that, without "b/"
#[test] fn hunk_header_without_counts()   // "@@ -1 +1 @@" → old_lines 1, new_lines 1
#[test] fn no_newline_marker_ignored()    // "\ No newline at end of file" adds no DiffLine
#[test] fn malformed_hunk_header_is_error() // "@@ -x +1 @@" → Err(AnalysisError::Diff { line: 4, .. })
```

- [ ] **Step 3: Run** `cargo test -p analysis diff` — expected: FAIL (`parse_unified` not defined).

- [ ] **Step 4: Implement `parse_unified`.** Take paths from the `---`/`+++` lines (strip the `a/`/`b/` prefix), and from `rename from`/`rename to` when there are no `---`/`+++` lines. Ignore the `diff --git` line's paths, because they are ambiguous when a path contains spaces. Track the old and new line counters across context lines.

- [ ] **Step 5: Run** `cargo test -p analysis` — expected: all PASS.

- [ ] **Step 6: Commit** — `git add Cargo.toml .gitignore crates && git commit -m "feat(analysis): workspace, output model, unified diff parser"`

---

### Task 2: Java parser and file outline

**Files:**
- Create: `crates/analysis/src/module.rs`, `src/java/mod.rs`, `src/java/parse.rs`
- Test: unit tests in `src/java/parse.rs` and `src/java/mod.rs`

**Interfaces:**
- Consumes: `MethodInfo`, `LineRange`, `Link`, `EntryPoint` (Task 1).
- Produces (`module.rs`):

```rust
pub struct ModuleGraph { pub methods: Vec<MethodInfo>, pub links: Vec<Link>, pub entry_points: Vec<EntryPoint> }
pub trait LanguageModule: Send + Sync {
    fn handles(&self, path: &str) -> bool;
    fn outline(&self, path: &str, text: &str) -> Vec<MethodInfo>;          // methods in one file
    fn graph(&self, files: &[(String, String)]) -> ModuleGraph;           // (path, text) of every handled head file
}
```

- Produces (`java/parse.rs`):

```rust
pub fn parse_java(path: &str, text: &str) -> JavaFile;
pub struct JavaFile { pub path: String, pub package: String, pub imports: Vec<Import>, pub types: Vec<TypeDecl> }
pub struct Import { pub path: String, pub wildcard: bool, pub is_static: bool }
pub enum TypeKind { Class, Interface, Enum, Record, Annotation }
pub struct TypeDecl { pub fqcn: String /* "com.acme.Outer.Inner" */, pub simple: String, pub kind: TypeKind,
                      pub is_abstract: bool, pub annotations: Vec<Annotation>,
                      pub extends: Vec<String>, pub implements: Vec<String>,  // as written, generics stripped
                      pub fields: Vec<Field>, pub methods: Vec<JavaMethod> }
pub struct Field { pub name: String, pub type_name: String }
pub struct Annotation { pub name: String /* simple name, no "@", package stripped */,
                        pub args: Vec<(String, Vec<String>)> /* positional arg uses key "value"; string quotes removed */ }
pub struct JavaMethod { pub name: String /* "<init>" for constructors */, pub params: Vec<Field>,
                        pub return_type: Option<String>, pub annotations: Vec<Annotation>, pub range: LineRange,
                        pub locals: Vec<Local>, pub calls: Vec<CallSite> }
pub struct Local { pub name: String, pub type_name: Option<String>, pub inferred: bool /* `var` */, pub byte: usize }
pub enum Receiver { None, This, Super, Name(String), ThisField(String), Call(Box<CallSite>), Unknown }
pub enum CallKind { Method, Constructor, MethodRef }
pub struct CallSite { pub kind: CallKind, pub receiver: Receiver, pub name: String, pub arg_count: usize,
                      pub line: u32, pub byte: usize, pub in_lambda: bool }
pub fn method_id(fqcn: &str, m: &JavaMethod) -> MethodId;   // "{fqcn}#{name}({param types joined by ','})"
```

- Produces (`java/mod.rs`): `pub struct JavaModule` with `JavaModule::new()`. In this task only `handles` (path ends with `.java`) and `outline` are implemented; `graph` returns `ModuleGraph` with methods only. Task 4 adds a `resolver: Box<dyn Resolver>` field (set to `TypeTrackingResolver` in `new()`) and fills `links`; Task 5 fills `entry_points`.

Rules the parser must follow:
- A method's range starts at the first comment node directly before it (javadoc), or else at its first annotation, and ends at its closing brace.
- Type names drop generics (`List<Order>` → `List`) and annotations, and keep qualified names (`com.x.Foo`, `Outer.Inner`).
- For a constructor call (`new T(…)`), the receiver is `Name("T")`. For a method reference (`Foo::bar`), the receiver is the left side as `Name`, with `arg_count` 0.
- `in_lambda` is true for calls whose ancestors include a `lambda_expression`.
- `is_test` is true when the path contains `src/test/`, or the method has `@Test`, `@ParameterizedTest`, `@RepeatedTest` or `@TestFactory`.
- `display` is `"{simple class}.{name}"`, or `"new {simple class}"` for constructors.

- [ ] **Step 1: Write failing tests** in `java/parse.rs`, each parsing an inline source:

```rust
#[test] fn package_and_imports()        // package com.acme; import com.x.Foo; import com.y.*; import static com.z.U.f;
                                        // → package "com.acme", imports [(com.x.Foo,false,false),(com.y,true,false),(com.z.U.f,false,true)]
#[test] fn extends_implements_strip_generics() // class A extends Base<String> implements Foo<Bar>, Baz → extends ["Base"], implements ["Foo","Baz"]
#[test] fn interface_extends()          // interface I extends J, K → kind Interface, extends ["J","K"]
#[test] fn nested_type_fqcn()           // class Outer { static class Inner {} } in com.acme → "com.acme.Outer.Inner"
#[test] fn fields_with_multiple_declarators() // private int a, b; → fields a:int, b:int
#[test] fn annotation_arguments()
    // @GetMapping("/{id}")                                  → [("value", ["/{id}"])]
    // @RequestMapping(value = "/x", method = RequestMethod.POST) → [("value",["/x"]),("method",["RequestMethod.POST"])]
    // @KafkaListener(topics = {"a", "b"})                   → [("topics",["a","b"])]
    // @org.springframework.web.bind.annotation.PostMapping → name "PostMapping", args []
#[test] fn range_includes_javadoc_and_annotations() // javadoc lines 3–5, @Override line 6, method lines 7–9 → range 3..=9
#[test] fn constructor_name()           // → name "<init>", method_id "com.acme.A#<init>(String)"
#[test] fn locals()                     // Foo f = …; var x = new Bar(); var y = compute();
                                        // → f: Some("Foo"), inferred false; x: Some("Bar"), inferred true; y: None, inferred true
#[test] fn call_receivers()
    // repo.save(o)        → Name("repo"), arg_count 1
    // this.mapper.toDto(o)→ ThisField("mapper")
    // save(o)             → None;  super.init() → Super
    // a.b().c()           → c with Call(b with Name("a"))
    // new OrderCreated(id)→ Constructor, Name("OrderCreated"), arg_count 1
    // list.forEach(x -> repo.save(x)) → the save call has in_lambda true; forEach has in_lambda false
    // Foo::bar            → MethodRef, Name("Foo"), name "bar"
    // each CallSite.line is the line of the call's name
#[test] fn syntax_error_keeps_parsable_methods() // "class A { void ok() { x(); } void broken( { }" → contains method "ok", no panic
```

and in `java/mod.rs`:

```rust
#[test] fn outline_ids_and_test_flag() // src/main/java/com/acme/A.java with ok() → id "com.acme.A#ok()", display "A.ok", is_test false
                                       // src/test/java/com/acme/ATest.java with @Test void t() → is_test true
```

- [ ] **Step 2: Run** `cargo test -p analysis java` — expected: FAIL.
- [ ] **Step 3: Implement `parse_java`** by walking the tree-sitter tree (`tree_sitter_java::LANGUAGE.into()`), and `JavaModule::outline` on top of it.
- [ ] **Step 4: Run** `cargo test -p analysis` — expected: all PASS.
- [ ] **Step 5: Commit** — `git commit -am "feat(analysis): Java parser and outline"` (add new files first).

---

### Task 3: Change detection and change ids

**Files:**
- Create: `crates/analysis/src/hash.rs`, `crates/analysis/src/changes.rs`
- Test: unit tests in both files

**Interfaces:**
- Consumes: `FileDiff`, `Hunk::added/removed` (Task 1); `MethodInfo`, `JavaModule::outline` (Task 2, test only).
- Produces:

```rust
// hash.rs
pub fn normalise(text: &str) -> String;   // split on whitespace, join with one space
pub fn change_id(kind: &str, key: &str, base_text: &str, head_text: &str) -> ChangeId;
    // sha256 of kind + "\0" + key + "\0" + normalise(base_text) + "\0" + normalise(head_text), lowercase hex

// changes.rs
pub struct FileSides<'a> { pub base_text: Option<&'a str>, pub head_text: Option<&'a str>,
                           pub base_methods: &'a [MethodInfo], pub head_methods: &'a [MethodInfo] }
pub fn changes_for_file(diff: &FileDiff, sides: &FileSides) -> Vec<Change>;
```

Rules:
- An added line belongs to the head method whose range contains its new line number. A removed line belongs to the base method whose range contains its old line number.
- Each method touched by at least one line becomes one `Method` change. The status is `Added` if the method exists only in head, `Deleted` if only in base, and `Modified` otherwise. Methods are matched between base and head by `MethodId`. Its `hunks` are the original hunks that touch it.
- The changed lines of a hunk that belong to no method form one `Hunk` change per original hunk, with that hunk as its `hunks`. Files that no module handles have empty method lists, so every hunk becomes a hunk change.
- ★ When a hunk touches a method, its blank (whitespace-only) changed lines outside methods are ignored, so the blank line added between two methods does not become a separate change. A hunk that touches no method always produces a hunk change, even if it is only blank lines.
- A `FileDiff` with no hunks (binary, pure rename, mode change) becomes one `Hunk` change with `binary` copied from the diff and empty `hunks`.
- Method change id: `change_id("method", method_id, base method text or "", head method text or "")`. The text is taken from the method's line range in that side's file.
- Hunk change id: `change_id("hunk", path, removed lines joined by "\n", added lines joined by "\n")`. When two hunk changes in one file get the same id, append `"#2"`, `"#3"`, … in hunk order. For a no-hunk diff, use `change_id("file", path, old_path or "", if binary "binary" else "")`.

- [ ] **Step 1: Write failing tests.** Build `FileDiff`s with `parse_unified` and hand-made `MethodInfo` lists:

```rust
#[test] fn modified_method()      // line 12 changed, method m at 10..=20 on both sides → 1 change, Method Modified, base 10..=20, head 10..=20
#[test] fn added_and_deleted_methods() // m only in head → Added (base None); n only in base → Deleted (head None)
#[test] fn hunk_spanning_method_and_field() // one hunk changes line 20 (end of m) and line 22 (field) → 1 Method + 1 Hunk change
#[test] fn blank_separator_next_to_new_method_ignored() // hunk adds "" + method m → 1 Method change, no Hunk change
#[test] fn unhandled_file_hunks()  // application.yml diff with 2 hunks, no methods → 2 Hunk changes
#[test] fn no_hunk_diff()          // binary diff → 1 Hunk change, binary true, hunks empty
#[test] fn id_survives_line_shift() // same base; headA has m at 10..=20; headB adds an unrelated method above so m is 30..=40
                                    // with the same text → m's id equal in both; editing a line inside m → different id
#[test] fn id_ignores_whitespace_amounts() // normalise("a  b\n\tc") == "a b c"
#[test] fn identical_hunks_get_distinct_ids() // two hunks each adding one blank line → ids differ, second ends with "#2"
#[test] fn broken_java_falls_back_to_hunk_changes()
    // head file from Task 2's syntax-error sample with a new line inside the unparsable "broken(" region,
    // methods from JavaModule::outline → the line becomes a Hunk change; no panic
```

- [ ] **Step 2: Run** `cargo test -p analysis changes hash` — expected: FAIL.
- [ ] **Step 3: Implement `normalise`, `change_id`, `changes_for_file`.**
- [ ] **Step 4: Run** `cargo test -p analysis` — expected: all PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(analysis): change detection and content-based change ids"`

---

### Task 4: Java type index and call resolver

**Files:**
- Create: `crates/analysis/src/java/index.rs`, `crates/analysis/src/java/resolve.rs`
- Modify: `crates/analysis/src/java/mod.rs` (`graph` fills `links`)
- Test: unit tests in `resolve.rs` (multi-file inline sources)

**Interfaces:**
- Consumes: `JavaFile`, `TypeDecl`, `JavaMethod`, `CallSite`, `Receiver`, `method_id` (Task 2).
- Produces:

```rust
// index.rs
pub struct Index { /* fqcn → TypeDecl ref, package → fqcns, fqcn → direct subtypes */ }
impl Index {
    pub fn build(files: &[JavaFile]) -> Index;
    pub fn resolve_type(&self, name: &str, file: &JavaFile, current: &TypeDecl) -> Option<String>;
        // order: nested types of current and its outer types, single-type import, same package,
        //        wildcard imports, fully qualified name; None if the type is not in the repo
    pub fn methods_named(&self, fqcn: &str, name: &str, arg_count: Option<usize>) -> Vec<MethodId>;
        // nearest class up the `extends` chain that declares a match; all its matches
    pub fn implementations(&self, fqcn: &str) -> Vec<String>;
        // transitive subtypes that are not interfaces and not abstract
    pub fn kind(&self, fqcn: &str) -> Option<(TypeKind, bool /* abstract */)>;
}
// resolve.rs
pub trait Resolver: Send + Sync { fn resolve(&self, files: &[JavaFile], index: &Index) -> Vec<Link>; }
pub struct TypeTrackingResolver;
```

Resolution rules (from the spec, plus builder calls marked ★):
- Receiver type, in this order:
  1. `None`/`This` → the current class.
  2. `Super` → its superclass.
  3. `Name(x)` → a local declared before the call (`Local.byte < CallSite.byte`), then a parameter, then a field of the class or its superclasses, then `x` as a type name (static call).
  4. `ThisField(x)` → the field `x`.
  5. `Call(inner)` → the return type of the resolved inner call.
- A `var` local takes the type from its `new T(…)` initializer. Without one, the call is dropped.
- Targets on type `T`:
  - If `T` is an interface or an abstract class, the call links to `methods_named` on each `implementations(T)` that has a match.
  - If there are no implementations, it links to `T`'s own declaration (for example a Spring Data repository).
  - Otherwise it links to `methods_named(T, …)`.
  - ★ A call on a concrete class does not fan out to subclasses.
- Constructors: `new T(…)` links to `T#<init>` with a matching argument count, only if a constructor is declared.
- Method references match by name with any argument count.
- `Certain` only when there is exactly one target and the receiver was exact: not a `var`, a chained call, a method reference, or ★ a call inside a lambda (the lambda may run later or not at all). Everything else is `Probable`.
- ★ When the receiver is a lambda parameter, its type is unknown, so the call is dropped.
- Unresolvable receivers and types outside the repo produce no link. Links are deduplicated on `(from, to, line)`.

- [ ] **Step 1: Write failing tests** (each asserts the exact `Vec<Link>` targets and confidence):

```rust
#[test] fn field_receiver_certain()
#[test] fn interface_single_impl_links_to_impl()      // to OrderServiceImpl#create(CreateOrder), Certain; not to the interface
#[test] fn interface_two_impls_probable()             // EventPublisher → Kafka… and Log… publish, both Probable
#[test] fn interface_without_impl_links_to_interface() // OrderRepository#save(Order), Certain
#[test] fn same_simple_name_resolved_by_import()      // com.a.Repo and com.b.Repo; caller imports com.b.Repo → com.b
#[test] fn same_package_and_wildcard_import()
#[test] fn overloads_same_arg_count_probable()        // two find(x) overloads → both Probable; find(x, y) not linked
#[test] fn inherited_method_resolved_in_superclass()  // call on Sub, method declared in Base → Base#m(), Certain
#[test] fn local_shadows_field()                      // local Foo repo, field Bar repo → Foo
#[test] fn var_with_new_is_probable() / var_without_new_dropped()
#[test] fn chained_call_uses_return_type()            // a.b().c(): b returns C → C#c(), Probable
#[test] fn call_in_lambda_probable()
#[test] fn external_types_dropped()                   // String s; s.trim(); List<Order> l; l.add(o) → no links
#[test] fn no_receiver_and_static_calls_certain()
#[test] fn constructor_links_only_when_declared()
#[test] fn method_reference_probable()                // OrderMapper::toDto → Probable
#[test] fn link_line_is_call_line()
```

- [ ] **Step 2: Run** `cargo test -p analysis resolve` — expected: FAIL.
- [ ] **Step 3: Implement `Index` and `TypeTrackingResolver`.** Wire `JavaModule::graph` so it parses the files with rayon `par_iter` (one tree-sitter `Parser` per thread), builds the `Index`, and runs `self.resolver.resolve`.
- [ ] **Step 4: Run** `cargo test -p analysis` — expected: all PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(analysis): Java type index and type-tracking resolver"`

---

### Task 5: Spring entry points

**Files:**
- Create: `crates/analysis/src/java/entry.rs`
- Modify: `crates/analysis/src/java/mod.rs` (`graph` fills `entry_points`)
- Test: unit tests in `entry.rs`

**Interfaces:**
- Consumes: `JavaFile`, `Annotation`, `method_id` (Task 2).
- Produces: `pub fn entry_points(files: &[JavaFile]) -> Vec<EntryPoint>;`

Rules:
- **HTTP:** the class has `@RestController` or `@Controller`, and the method has `@GetMapping`/`@PostMapping`/`@PutMapping`/`@DeleteMapping`/`@PatchMapping`/`@RequestMapping`.
  - The verb comes from the annotation name. For `@RequestMapping`, it comes from the `method` argument (`RequestMethod.PUT` → `PUT`), or is `ALL` when there is none.
  - The path is the class `@RequestMapping` path joined with the method path, taken from `value` or `path`, first value only. The result has exactly one `/` between parts and a leading `/`.
  - The title is `"{verb} {path}"`.
- **Kafka:** `@KafkaListener` with the `topics` argument, title `"@KafkaListener {topics joined by ', '}"`.
- **RabbitMQ:** `@RabbitListener` with the `queues` argument, title `"@RabbitListener {queues joined by ', '}"`.
- **Events:** `@EventListener`, where `event_type` is the simple name of the first parameter's type. Title `"@EventListener {event_type}"`.
- **Scheduled:** `@Scheduled`, title `"@Scheduled {display}"`.
- Annotation values that are not string literals (for example `ApiPaths.ORDERS` or `"${app.topic}"`) are kept as source text.
- Methods in test files are never entry points.

- [ ] **Step 1: Write failing tests:**

```rust
#[test] fn post_mapping_with_class_prefix()   // @RestController @RequestMapping("/orders") + @PostMapping → Http{POST,"/orders"}, title "POST /orders"
#[test] fn path_joining()                     // "/orders/" + "/{id}" → "/orders/{id}"; no class mapping + "items" → "/items"
#[test] fn request_mapping_verbs()            // method = RequestMethod.PUT → PUT; none → "ALL /x"
#[test] fn controller_annotation_works()
#[test] fn mapping_without_controller_ignored() / controller_method_without_mapping_ignored()
#[test] fn constant_path_kept_as_text()       // @GetMapping(ApiPaths.ORDERS) → path "/ApiPaths.ORDERS"
#[test] fn listeners_and_scheduled()          // Kafka topics {"a","b"} → "@KafkaListener a, b"; Rabbit queues "q";
                                              // @EventListener void on(OrderCreated e) → "@EventListener OrderCreated";
                                              // @Scheduled(cron="…") run() in BulkImportJob → "@Scheduled BulkImportJob.run"
#[test] fn fully_qualified_annotation()       // @org.springframework.kafka.annotation.KafkaListener(topics="x") → Kafka
#[test] fn test_files_never_entry_points()
```

- [ ] **Step 2: Run** `cargo test -p analysis entry` — expected: FAIL.
- [ ] **Step 3: Implement `entry_points`** and call it from `JavaModule::graph`.
- [ ] **Step 4: Run** `cargo test -p analysis` — expected: all PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(analysis): Spring entry points"`

---

### Task 6: Flow building and ordering

**Files:**
- Create: `crates/analysis/src/flows.rs`
- Test: unit tests in `flows.rs` with hand-built `MethodInfo`, `Link`, `Change`, `EntryPoint` values (no parsing)

**Interfaces:**
- Consumes: model types (Task 1).
- Produces:

```rust
pub fn build_flows(changes: &[Change], methods: &BTreeMap<MethodId, MethodInfo>,
                   links: &[Link], entries: &[EntryPoint]) -> Vec<Flow>;
```

Algorithm:
- Links whose `from` is a test method are ignored for walking up and for `other_callers`.
- For each non-test `Method` change, run a breadth-first search up the callers from the changed method, with a visited set.
  - Every entry point reached gets a path. The chain is the shortest caller path, from the entry down to the changed method. If several are equally short, the first link in `links` order wins.
  - If no entry point is reached, the roots are the reached methods that have no callers, and each root gets a path the same way.
  - If there is no such root (a cycle with no outside caller), the root is the changed method itself.
- `Step.via` and `Step.call_line` come from the link into that step. The first step has `None` for both.
- ★ `callees` go one level down only (the chip row shows what the change calls, not the whole subtree). They are the direct links out of the changed method, deduplicated by target, sorted by `line`, each with `via` set to the link's confidence.
- `other_callers` are the direct non-test callers of the changed method, minus the step before it in the chain, sorted.
- **Flows:**
  - **Entry flows:** one per entry point with at least one path, `id` `"entry:{method}"`, title from the entry point.
  - **Orphan flows:** one per root, `id` `"root:{method}"`, title is the root's `display`.
  - **Tests:** one flow (`id` `"tests"`, title `"Tests"`) with the test method changes.
  - **Other changes:** one flow (`id` `"other"`, title `"Other changes"`) with all hunk changes.
  - A flow with nothing in it is not emitted.
- **Order:**
  - Entry flows first. HTTP comes before Kafka, RabbitMQ and events, which come before scheduled. Ties are broken by the entry method's path, then its line.
  - Then orphan flows, by path and then line. Then Tests, then Other changes.
  - Inside a flow, paths and `changes` are ordered by path, then line (the head line, or the base line for deleted methods, or the first hunk's line for hunk changes).

- [ ] **Step 1: Write failing tests:**

```rust
#[test] fn single_chain()                    // entry E → a → changed b: chain [E, a, b], via/call_line from links
#[test] fn change_in_two_entry_flows()       // reached from E1 and E2 → both flows list the change id; result has 1 Change
#[test] fn entry_without_changes_not_emitted()
#[test] fn change_is_entry_point()           // chain [change]
#[test] fn shortest_path_wins()              // E→a→b→c and E→c → chain [E, c]
#[test] fn cycle_terminates()                // E→a, a→b, b→a, b changed → chain [E, a, b], no repeats
#[test] fn cycle_without_outside_caller_is_orphan() // a↔b, b changed, no callers → Orphan flow "root:b"
#[test] fn orphan_root_with_two_changes()    // root R calls changed x and y → one Orphan flow, 2 paths
#[test] fn callees_sorted_by_line_keep_confidence()
#[test] fn other_callers_exclude_predecessor_and_tests()
#[test] fn test_callers_ignored()            // only caller is a test method → Orphan flow rooted at the change
#[test] fn deleted_method_is_orphan()        // Deleted change, method info from base → Orphan flow, chain [it]
#[test] fn flow_order()                      // Scheduled, Kafka, Http entries + orphan + test + hunk changes
                                             // → [Http, Kafka, Scheduled, Orphan, Tests, Other]
```

- [ ] **Step 2: Run** `cargo test -p analysis flows` — expected: FAIL.
- [ ] **Step 3: Implement `build_flows`.**
- [ ] **Step 4: Run** `cargo test -p analysis` — expected: all PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(analysis): flow building and ordering"`

---

### Task 7: `analyze()`, git source, CLI and end-to-end fixture

**Files:**
- Create: `crates/analysis/src/source.rs`, `crates/analysis/tests/perf.rs`
- Modify: `crates/analysis/src/lib.rs`
- Create: `crates/analysis-cli/{Cargo.toml,src/main.rs,src/git.rs,tests/common/mod.rs,tests/spring_shop.rs}`
- Create: `fixtures/spring-shop/base/**`, `fixtures/spring-shop/head/**`

**Interfaces:**
- Consumes: everything above.
- Produces:

```rust
// source.rs
pub trait Source {
    fn list_files(&self, commit: &str) -> Result<Vec<String>, AnalysisError>;
    fn read_files(&self, commit: &str, paths: &[String]) -> Result<Vec<Option<String>>, AnalysisError>;
        // same order as `paths`; None when missing or not UTF-8
}
pub struct MemorySource { pub commits: HashMap<String, BTreeMap<String, String>> }  // impl Source
// lib.rs
pub struct AnalysisInput { pub base: String, pub head: String, pub diff: String /* unified diff text */ }
pub fn default_modules() -> Vec<Box<dyn LanguageModule>>;   // [JavaModule::new()]
pub fn analyze(input: &AnalysisInput, source: &dyn Source,
               modules: &[Box<dyn LanguageModule>]) -> Result<AnalysisResult, AnalysisError>;
// analysis-cli/src/git.rs
pub struct GitSource { repo: PathBuf }
impl GitSource { pub fn new(repo: PathBuf) -> Self;
                 pub fn diff(&self, base: &str, head: &str) -> Result<String, AnalysisError>; }
impl Source for GitSource
```

`GitSource::diff` must run git with `-c core.quotepath=false` so non-ASCII paths are not quoted (the Task 1 diff parser does not unquote paths).

`analyze` steps:
1. Parse the diff.
2. Read the head text of every file a module handles, and run `module.graph` once per module.
3. Read the base text (from `old_path`) and head text of the changed handled files, and outline both sides.
4. Run `changes_for_file` on each file diff.
5. Build `methods`: the graph's methods plus the base `MethodInfo` of each deleted method change.
6. Run `build_flows`.

`GitSource` runs `git -c core.quotePath=false -C <repo> …`:
- `diff --no-color --no-ext-diff --find-renames --unified=3 <base> <head>`
- `ls-tree -r -z --name-only <commit>`
- `cat-file --batch`, fed `<commit>:<path>\n` lines. Write stdin from a separate thread while stdout is read, so a large batch can't deadlock.

It rejects a commit argument that starts with `-`. Any git failure becomes `AnalysisError::Source` with git's stderr.

CLI: `call-trail-analyze --repo <dir> --base <commit> --head <commit> [--pretty]`. On success it prints `AnalysisResult` as JSON on stdout and exits with 0. On error it prints the message on stderr and exits with 1. Add the CLI deps with `cargo add clap --features derive`, `cargo add serde_json`, `cargo add --path ../analysis`, and `cargo add --dev tempfile serde_json`.

**Fixture** (`fixtures/spring-shop`, package root `com.acme.shop`, sources under `src/main/java/com/acme/shop/`). Base and head differ only where the table says:

| File | Content (both commits unless stated) |
|---|---|
| `order/OrderController.java` | `@RestController @RequestMapping("/orders")`; field `OrderService orderService`; `@PostMapping create(@RequestBody CreateOrder req)` → `orderService.create(req)`; `@GetMapping("/{id}") get(@PathVariable long id)` → `orderService.find(id)` |
| `order/OrderService.java` | interface: `create(CreateOrder)`, `find(long)`, `markPaid(long)` |
| `order/OrderServiceImpl.java` | `@Service implements OrderService`; fields `OrderRepository repo`, `OrderMapper mapper`, `EventPublisher events`, `OrderValidator validator`. `create`: base has a null check on `req.customer()`, then `validator.validate(req)`, `repo.save(mapper.toEntity(req))`, `return mapper.toDto(order)`; **head** removes the null check, adds `events.publish(new OrderCreated(order.getId()))`, and adds `import com.acme.shop.events.OrderCreated;`. `find` and `markPaid` (calls `validator.check(order)`) are unchanged |
| `order/OrderValidator.java` | `validate(CreateOrder)` (**head** adds one check), `check(Order)` |
| `order/OrderMapper.java` | `toEntity(CreateOrder)`, `toDto(Order)` |
| `order/OrderRepository.java` | interface, no implementation: `save(Order)`, `findById(long)` |
| `order/Order.java` | class with `getId()`; **head** adds field `private String note;` |
| `order/CreateOrder.java`, `order/OrderDto.java` | records |
| `events/EventPublisher.java` | interface `publish(Object)`; implemented by `events/KafkaEventPublisher.java` and `events/LogEventPublisher.java` |
| `events/OrderCreated.java` | **head only**: `record OrderCreated(long orderId) {}` |
| `jobs/BulkImportJob.java` | `@Scheduled(cron = "0 0 * * * *") run()` → `orderService.create(...)` |
| `payments/PaymentListener.java` | `@KafkaListener(topics = "payments") onPayment(String id)` → `orderService.markPaid(Long.parseLong(id))`; **head** adds one log statement |
| `legacy/LegacyExporter.java` | `export()` with no callers; **head** changes one line |
| `src/main/resources/application.yml` | **head** changes one value |
| `src/test/java/com/acme/shop/order/OrderServiceImplTest.java` | base has `@Test findReturnsDto()`; **head** adds `@Test createPublishesEvent()` calling `service.create(...)` |

Keep each **head** edit more than 6 lines away from any other edit in the same file, so `--unified=3` gives each its own hunk.

`tests/common/mod.rs`: `pub fn fixture_repo(name: &str) -> (tempfile::TempDir, String /* base */, String /* head */)`. It copies `base/` into a temp dir and commits, then replaces the tree with `head/` (deleting first so removals show) and commits. Git runs with `-c user.name=test -c user.email=test@example.com`, and the function returns both commit hashes.

- [ ] **Step 1: Write the fixture files** as in the table.

- [ ] **Step 2: Write failing tests.** In `crates/analysis-cli/tests/spring_shop.rs`, run the binary (`env!("CARGO_BIN_EXE_call-trail-analyze")`) on `fixture_repo("spring-shop")`, deserialize stdout into `AnalysisResult`, and assert:

```rust
#[test] fn spring_shop_changes()
    // changes.len() == 9
    // Method Modified: OrderServiceImpl.create, OrderValidator.validate, PaymentListener.onPayment, LegacyExporter.export
    // Method Added, is_test: OrderServiceImplTest.createPublishesEvent
    // Hunk: …/order/OrderServiceImpl.java (import), …/order/Order.java, …/events/OrderCreated.java, src/main/resources/application.yml
#[test] fn spring_shop_flows()
    // titles in order: ["POST /orders", "@KafkaListener payments", "@Scheduled BulkImportJob.run",
    //                   "LegacyExporter.export", "Tests", "Other changes"]   (no flow for GET /orders/{id})
    // POST /orders: path for create has chain displays [OrderController.create, OrderServiceImpl.create], 2nd step via Certain;
    //   callees include OrderValidator.validate (Certain), OrderRepository.save (Certain),
    //   KafkaEventPublisher.publish and LogEventPublisher.publish (both Probable);
    //   other_callers == [BulkImportJob.run's id]
    //   path for validate has chain [OrderController.create, OrderServiceImpl.create, OrderValidator.validate]
    // @KafkaListener payments: one path, chain [PaymentListener.onPayment]
    // @Scheduled BulkImportJob.run: paths for create and validate
    // Other changes: changes ordered by path (the three src/main/java files, then application.yml)
#[test] fn rejects_option_like_commit()   // --base -x → exit code 1, stderr mentions the commit
#[test] fn git_source_reads_unusual_paths()
    // repo with "docs/notas pt é.md" and a non-UTF-8 file; read_files(head, [both, "missing.txt"])
    // → [Some(text), None, None]; a rename with edits of "a b/Old.java" → change path is the new path
```

In `crates/analysis/tests/perf.rs`:

```rust
#[test] #[ignore] fn perf_3000_files()
    // MemorySource with 3,000 generated classes in 30 packages; each has 5 methods, each calling a method
    // of the next class through a field; diff edits one method → analyze() completes in < 3 s
```

- [ ] **Step 3: Run** `cargo test --workspace` — expected: FAIL (missing `analyze`, CLI and `GitSource`).
- [ ] **Step 4: Implement `MemorySource`, `analyze`, `default_modules`, `GitSource` and `main.rs`.**
- [ ] **Step 5: Run** `cargo test --workspace` — expected: all PASS.
- [ ] **Step 6: Run** `cargo test -p analysis --release --test perf -- --ignored` — expected: PASS.
- [ ] **Step 7: Run** `cargo clippy --workspace --all-targets -- -D warnings` — expected: no warnings.
- [ ] **Step 8: Commit** — `git add -A crates fixtures && git commit -m "feat: analyze pipeline, git source, call-trail-analyze CLI"`
