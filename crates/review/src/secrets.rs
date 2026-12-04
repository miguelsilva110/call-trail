use std::collections::HashMap;
use std::sync::Mutex;

use crate::error::ReviewError;

pub trait SecretStore: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<String>, ReviewError>;
    fn set(&self, key: &str, value: &str) -> Result<(), ReviewError>;
    fn delete(&self, key: &str) -> Result<(), ReviewError>;
}

pub const KEYCHAIN_SERVICE: &str = "call-trail";

/// The macOS Keychain (through the `keyring` crate).
pub struct KeychainStore {
    service: String,
}

impl KeychainStore {
    pub fn new() -> Self {
        KeychainStore {
            service: KEYCHAIN_SERVICE.to_string(),
        }
    }

    pub fn with_service(service: &str) -> Self {
        KeychainStore {
            service: service.to_string(),
        }
    }

    fn entry(&self, key: &str) -> Result<keyring::Entry, ReviewError> {
        keyring::Entry::new(&self.service, key).map_err(|e| ReviewError::Keychain(e.to_string()))
    }
}

impl Default for KeychainStore {
    fn default() -> Self {
        Self::new()
    }
}

impl SecretStore for KeychainStore {
    fn get(&self, key: &str) -> Result<Option<String>, ReviewError> {
        match self.entry(key)?.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(ReviewError::Keychain(e.to_string())),
        }
    }

    fn set(&self, key: &str, value: &str) -> Result<(), ReviewError> {
        self.entry(key)?
            .set_password(value)
            .map_err(|e| ReviewError::Keychain(e.to_string()))
    }

    fn delete(&self, key: &str) -> Result<(), ReviewError> {
        match self.entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(ReviewError::Keychain(e.to_string())),
        }
    }
}

#[derive(Default)]
pub struct MemoryStore {
    map: Mutex<HashMap<String, String>>,
}

impl SecretStore for MemoryStore {
    fn get(&self, key: &str) -> Result<Option<String>, ReviewError> {
        Ok(self.map.lock().map_err(poison)?.get(key).cloned())
    }

    fn set(&self, key: &str, value: &str) -> Result<(), ReviewError> {
        self.map
            .lock()
            .map_err(poison)?
            .insert(key.to_string(), value.to_string());
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), ReviewError> {
        self.map.lock().map_err(poison)?.remove(key);
        Ok(())
    }
}

fn poison<T>(_: T) -> ReviewError {
    ReviewError::Keychain("secret store lock poisoned".into())
}

/// Keychain key for the token of one GitLab server.
pub fn token_key(server_url: &str) -> String {
    let host = url::Url::parse(server_url.trim())
        .ok()
        .and_then(|u| {
            u.host_str().map(|h| match u.port() {
                Some(p) => format!("{}:{p}", h.to_lowercase()),
                None => h.to_lowercase(),
            })
        })
        .unwrap_or_else(|| server_url.trim().to_lowercase());
    format!("gitlab-token:{host}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_roundtrip() {
        let s = MemoryStore::default();
        assert_eq!(s.get("k").unwrap(), None);
        s.set("k", "v").unwrap();
        assert_eq!(s.get("k").unwrap().as_deref(), Some("v"));
        s.delete("k").unwrap();
        assert_eq!(s.get("k").unwrap(), None);
        s.delete("k").unwrap();
    }

    #[test]
    fn token_key_is_stable_per_host() {
        let a = token_key("https://GitLab.Example.com/");
        assert_eq!(a, "gitlab-token:gitlab.example.com");
        assert_eq!(a, token_key("https://gitlab.example.com"));
        assert_ne!(a, token_key("https://other.example.com"));
        assert_eq!(
            token_key("https://h.example.com:8443"),
            "gitlab-token:h.example.com:8443"
        );
    }

    /// Touches the real Keychain, which may show a prompt: run with `--ignored`.
    #[test]
    #[ignore]
    fn keychain_roundtrip() {
        let s = KeychainStore::with_service("call-trail-test");
        s.set("probe", "secret").unwrap();
        assert_eq!(s.get("probe").unwrap().as_deref(), Some("secret"));
        s.delete("probe").unwrap();
        assert_eq!(s.get("probe").unwrap(), None);
    }
}
