// Hand-written mirror of the backend's JSON. `sample-open-mr.json` is produced by the Rust
// side (src-tauri/tests/sample.rs) and checked against these types in types.test.ts.

export type Confidence = { type: 'certain' } | { type: 'probable' };

export interface LineRange {
  start: number;
  end: number;
}

export interface MethodInfo {
  id: string;
  display: string;
  path: string;
  range: LineRange;
  is_test: boolean;
}

export interface Link {
  from: string;
  to: string;
  line: number;
  confidence: Confidence;
}

export type EntryKind =
  | { type: 'http'; verb: string; path: string }
  | { type: 'graphql'; operation: string }
  | { type: 'kafka'; topics: string[] }
  | { type: 'rabbit'; queues: string[] }
  | { type: 'event'; event_type: string }
  | { type: 'scheduled' };

export interface EntryPoint {
  method: string;
  kind: EntryKind;
  title: string;
}

export type DiffLine = { type: 'context' | 'added' | 'removed'; text: string };

export interface Hunk {
  old_start: number;
  old_lines: number;
  new_start: number;
  new_lines: number;
  lines: DiffLine[];
}

export type ChangeStatus = { type: 'added' | 'deleted' | 'modified' };

export type ChangeKind =
  | { type: 'method'; method: string; display: string; status: ChangeStatus; is_test: boolean }
  | { type: 'hunk'; binary: boolean };

export interface Change {
  id: string;
  kind: ChangeKind;
  path: string;
  old_path: string | null;
  base: LineRange | null;
  head: LineRange | null;
  hunks: Hunk[];
}

export interface Step {
  method: string;
  via: Confidence | null;
  call_line: number | null;
}

export interface FlowPath {
  change: string;
  chain: Step[];
  callees: Step[];
  other_callers: string[];
}

export interface Flow {
  id: string;
  kind: { type: 'entry' | 'orphan' | 'tests' | 'other' };
  title: string;
  entry: EntryPoint | null;
  paths: FlowPath[];
  changes: string[];
}

export interface AnalysisResult {
  base: string;
  head: string;
  methods: Record<string, MethodInfo>;
  changes: Change[];
  links: Link[];
  flows: Flow[];
}

export interface MrRef {
  host_url: string;
  project_path: string;
  iid: number;
}

export interface MrMeta {
  title: string;
  author: string;
  source_branch: string;
  target_branch: string;
  web_url: string;
  project_id: number;
  clone_url: string;
  diff_refs: { base_sha: string; start_sha: string; head_sha: string };
}

export interface ChangedFile {
  path: string;
  old_path: string | null;
  status: string;
}

export interface MrView {
  mr: MrRef;
  meta: MrMeta;
  analysis: AnalysisResult;
  files: ChangedFile[];
}

export type LineSide = 'old' | 'new';

export interface PendingComment {
  id: number;
  kind: 'general' | 'line';
  body: string;
  change_id: string | null;
  old_path: string | null;
  new_path: string | null;
  side: LineSide | null;
  line: number | null;
}

export interface Progress {
  total: number;
  reviewed: number;
}

export interface OpenMr {
  view: MrView;
  reviewed: string[];
  comments: PendingComment[];
  order: string[];
  progress: Progress;
}

export type TokenSource = 'saved' | 'env' | 'glab';

export interface SettingsView {
  server_url: string | null;
  has_token: boolean;
  token_source: TokenSource | null;
}

export interface RecentMr {
  project: string;
  iid: number;
  title: string;
  web_url: string;
}

export interface MrKey {
  project: string;
  iid: number;
}

export type Decision = 'approve' | 'request_changes';

/** What the backend returns when a command fails. */
export interface AppError {
  kind: string;
  message?: string;
}
