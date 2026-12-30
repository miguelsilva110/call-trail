use std::collections::{BTreeMap, HashMap};

use crate::error::AnalysisError;

pub trait Source {
    fn list_files(&self, commit: &str) -> Result<Vec<String>, AnalysisError>;
    /// Same order as `paths`; `None` when the file is missing or not UTF-8.
    fn read_files(
        &self,
        commit: &str,
        paths: &[String],
    ) -> Result<Vec<Option<String>>, AnalysisError>;
}

#[derive(Debug, Default)]
pub struct MemorySource {
    pub commits: HashMap<String, BTreeMap<String, String>>,
}

impl MemorySource {
    fn commit(&self, commit: &str) -> Result<&BTreeMap<String, String>, AnalysisError> {
        self.commits
            .get(commit)
            .ok_or_else(|| AnalysisError::Source(format!("unknown commit {commit}")))
    }
}

impl Source for MemorySource {
    fn list_files(&self, commit: &str) -> Result<Vec<String>, AnalysisError> {
        Ok(self.commit(commit)?.keys().cloned().collect())
    }

    fn read_files(
        &self,
        commit: &str,
        paths: &[String],
    ) -> Result<Vec<Option<String>>, AnalysisError> {
        let files = self.commit(commit)?;
        Ok(paths.iter().map(|p| files.get(p).cloned()).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_source_reads_in_order() {
        let mut s = MemorySource::default();
        s.commits.insert(
            "c".into(),
            BTreeMap::from([("a".to_string(), "1".to_string()), ("b".into(), "2".into())]),
        );
        assert_eq!(s.list_files("c").unwrap(), ["a", "b"]);
        let got = s
            .read_files("c", &["b".into(), "zz".into(), "a".into()])
            .unwrap();
        assert_eq!(got, [Some("2".to_string()), None, Some("1".to_string())]);
        assert!(s.list_files("nope").is_err());
    }
}
