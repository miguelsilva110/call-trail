use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::ReviewError;

const FILE: &str = "settings.json";

/// Plain settings. The token is not here; it lives in the Keychain.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub server_url: String,
}

fn io(e: impl std::fmt::Display) -> ReviewError {
    ReviewError::Store(format!("settings: {e}"))
}

impl Settings {
    pub fn load(dir: &Path) -> Result<Option<Settings>, ReviewError> {
        match fs::read_to_string(dir.join(FILE)) {
            Ok(text) => serde_json::from_str(&text).map(Some).map_err(io),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io(e)),
        }
    }

    pub fn save(&self, dir: &Path) -> Result<(), ReviewError> {
        fs::create_dir_all(dir).map_err(io)?;
        let text = serde_json::to_string_pretty(self).map_err(io)?;
        fs::write(dir.join(FILE), text).map_err(io)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_roundtrip_and_missing_file_is_none() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Settings::load(dir.path()).unwrap(), None);
        let s = Settings {
            server_url: "https://gitlab.example.com".into(),
        };
        s.save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()).unwrap(), Some(s));
    }

    #[test]
    fn settings_file_has_no_token_field() {
        let dir = tempfile::tempdir().unwrap();
        Settings {
            server_url: "https://g".into(),
        }
        .save(dir.path())
        .unwrap();
        let text = fs::read_to_string(dir.path().join(FILE))
            .unwrap()
            .to_lowercase();
        assert!(!text.contains("token"));
    }

    #[test]
    fn corrupt_file_is_an_error_not_a_panic() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(FILE), "{nope").unwrap();
        assert!(Settings::load(dir.path()).is_err());
    }
}
