//! `call-trail-mr <merge request url>`: loads an MR with the saved settings and the Keychain
//! token, and prints the result as JSON. Used to check the host and git setup without the app.

use std::path::PathBuf;
use std::process::ExitCode;

use review::host::gitlab::GitLab;
use review::repo::{Askpass, RepoCache};
use review::secrets::{KeychainStore, SecretStore, token_key};
use review::service::load_mr;
use review::settings::Settings;

fn data_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    home.join("Library/Application Support/call-trail")
}

fn run(url: &str) -> Result<String, review::ReviewError> {
    let dir = data_dir();
    let settings = Settings::load(&dir)?.ok_or_else(|| {
        review::ReviewError::Invalid(format!("no settings found in {}", dir.display()))
    })?;
    let key = token_key(&settings.server_url);
    let token = KeychainStore::new()
        .get(&key)?
        .ok_or(review::ReviewError::Auth)?;
    let helper = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("call-trail-askpass")))
        .unwrap_or_else(|| PathBuf::from("call-trail-askpass"));
    let cache = RepoCache::new(
        dir.join("repos"),
        Some(Askpass {
            helper,
            keychain_key: key,
        }),
    );
    let host = GitLab::new(&settings.server_url, &token)?;
    let view = load_mr(url, &settings, &host, &cache)?;
    serde_json::to_string(&view).map_err(|e| review::ReviewError::Invalid(e.to_string()))
}

fn main() -> ExitCode {
    let Some(url) = std::env::args().nth(1) else {
        eprintln!("usage: call-trail-mr <merge request url>");
        return ExitCode::from(2);
    };
    match run(&url) {
        Ok(json) => {
            println!("{json}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}
