use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub type MethodId = String;
pub type ChangeId = String;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LineRange {
    pub start: u32,
    pub end: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MethodInfo {
    pub id: MethodId,
    pub display: String,
    pub path: String,
    pub range: LineRange,
    pub is_test: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Confidence {
    Certain,
    Probable,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub from: MethodId,
    pub to: MethodId,
    pub line: u32,
    pub confidence: Confidence,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EntryKind {
    Http { verb: String, path: String },
    Graphql { operation: String },
    Kafka { topics: Vec<String> },
    Rabbit { queues: Vec<String> },
    Event { event_type: String },
    Scheduled,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntryPoint {
    pub method: MethodId,
    pub kind: EntryKind,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DiffLine {
    Context { text: String },
    Added { text: String },
    Removed { text: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hunk {
    pub old_start: u32,
    pub old_lines: u32,
    pub new_start: u32,
    pub new_lines: u32,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChangeStatus {
    Added,
    Deleted,
    Modified,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChangeKind {
    Method {
        method: MethodId,
        display: String,
        status: ChangeStatus,
        is_test: bool,
    },
    Hunk {
        binary: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub id: ChangeId,
    pub kind: ChangeKind,
    pub path: String,
    pub old_path: Option<String>,
    pub base: Option<LineRange>,
    pub head: Option<LineRange>,
    pub hunks: Vec<Hunk>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub method: MethodId,
    pub via: Option<Confidence>,
    pub call_line: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlowPath {
    pub change: ChangeId,
    pub chain: Vec<Step>,
    pub callees: Vec<Step>,
    pub other_callers: Vec<MethodId>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FlowKind {
    Entry,
    Orphan,
    Tests,
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Flow {
    pub id: String,
    pub kind: FlowKind,
    pub title: String,
    pub entry: Option<EntryPoint>,
    pub paths: Vec<FlowPath>,
    pub changes: Vec<ChangeId>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnalysisResult {
    pub base: String,
    pub head: String,
    pub methods: BTreeMap<MethodId, MethodInfo>,
    pub changes: Vec<Change>,
    pub links: Vec<Link>,
    pub flows: Vec<Flow>,
}
