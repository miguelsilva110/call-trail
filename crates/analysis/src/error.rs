#[derive(Debug, thiserror::Error)]
pub enum AnalysisError {
    #[error("diff line {line}: {message}")]
    Diff { line: usize, message: String },
    #[error("source: {0}")]
    Source(String),
}
