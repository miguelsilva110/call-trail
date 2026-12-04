use analysis::model::AnalysisResult;
use analysis::{AnalysisInput, analyze, default_modules};
use serde::{Deserialize, Serialize};

use crate::error::ReviewError;
use crate::host::url::parse_mr_url;
use crate::host::{HostProvider, MrMeta, MrRef};
use crate::repo::RepoCache;
use crate::settings::Settings;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChangedFile {
    pub path: String,
    pub old_path: Option<String>,
    /// `added`, `deleted`, `renamed` or `modified`.
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MrView {
    pub mr: MrRef,
    pub meta: MrMeta,
    pub analysis: AnalysisResult,
    pub files: Vec<ChangedFile>,
}

/// Reads the MR link, fetches its refs into the cache and analyses the change between the
/// MR's base and head commits.
pub fn load_mr(
    url: &str,
    settings: &Settings,
    host: &dyn HostProvider,
    cache: &RepoCache,
) -> Result<MrView, ReviewError> {
    let mr = parse_mr_url(url, &settings.server_url)?;
    let meta = host.fetch_mr(&mr)?;
    let dir = cache.open(&mr.host_url, &mr.project_path)?;
    cache.fetch_mr(&meta.clone_url, &dir, mr.iid, &meta.target_branch)?;
    let git = cache.git_source(&dir);
    let base = meta.diff_refs.base_sha.clone();
    let head = meta.diff_refs.head_sha.clone();
    let diff = git.diff(&base, &head)?;
    let files = analysis::diff::parse_unified(&diff)?
        .into_iter()
        .map(|d| {
            let status = match (&d.old_path, &d.new_path) {
                (None, _) => "added",
                (_, None) => "deleted",
                (Some(o), Some(n)) if o != n => "renamed",
                _ => "modified",
            };
            ChangedFile {
                path: d.path().to_string(),
                old_path: d
                    .old_path
                    .clone()
                    .filter(|o| Some(o) != d.new_path.as_ref()),
                status: status.to_string(),
            }
        })
        .collect();
    let analysis = analyze(
        &AnalysisInput { base, head, diff },
        &git,
        &default_modules(),
    )?;
    Ok(MrView {
        mr,
        meta,
        analysis,
        files,
    })
}
