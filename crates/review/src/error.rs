use serde::{Deserialize, Serialize};

/// Messages never contain tokens or clone URLs with credentials.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "kind", content = "message", rename_all = "snake_case")]
pub enum ReviewError {
    #[error("{0}")]
    Url(String),
    #[error("GitLab rejected the token (401). Check the access token in settings.")]
    Auth,
    #[error("The token has no access to this merge request (403).")]
    Forbidden,
    #[error("Merge request not found (404). Check the link and the server URL.")]
    NotFound,
    #[error("{0}")]
    Http(String),
    #[error("git: {0}")]
    Git(String),
    #[error("keychain: {0}")]
    Keychain(String),
    #[error("analysis: {0}")]
    Analysis(String),
    #[error("store: {0}")]
    Store(String),
    #[error("{0}")]
    Invalid(String),
}

impl From<analysis::AnalysisError> for ReviewError {
    fn from(e: analysis::AnalysisError) -> Self {
        ReviewError::Analysis(e.to_string())
    }
}
