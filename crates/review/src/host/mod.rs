pub mod gitlab;
pub mod url;

use serde::{Deserialize, Serialize};

use crate::error::ReviewError;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MrRef {
    pub host_url: String,
    pub project_path: String,
    pub iid: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiffRefs {
    pub base_sha: String,
    pub start_sha: String,
    pub head_sha: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MrMeta {
    pub title: String,
    pub author: String,
    pub source_branch: String,
    pub target_branch: String,
    pub web_url: String,
    pub project_id: u64,
    pub clone_url: String,
    pub diff_refs: DiffRefs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineSide {
    Old,
    New,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LineComment {
    pub body: String,
    pub old_path: String,
    pub new_path: String,
    pub side: LineSide,
    pub line: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Approve,
    RequestChanges,
}

pub trait HostProvider {
    fn fetch_mr(&self, mr: &MrRef) -> Result<MrMeta, ReviewError>;
    fn submit(
        &self,
        mr: &MrRef,
        meta: &MrMeta,
        general: Option<&str>,
        lines: &[LineComment],
        decision: Decision,
    ) -> Result<(), ReviewError>;
}
