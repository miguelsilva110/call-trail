//! `call-trail-mr <merge request url>`: loads an MR with the saved settings and the same token
//! sources as the app, and prints the result as JSON. Used to check the host and git setup
//! without the window. Set `CALL_TRAIL_DATA_DIR` to use another data folder.

use std::path::PathBuf;
use std::process::ExitCode;

use review::credentials::Credentials;
use review::host::gitlab::GitLab;
use review::repo::{Askpass, RepoCache};
use review::secrets::KeychainStore;
use review::service::load_mr;
use review::settings::Settings;

const APP_ID: &str = "dev.miguelsilva.calltrail";

/// The folder the Tauri app uses for its data.
fn data_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("CALL_TRAIL_DATA_DIR") {
        return PathBuf::from(d);
    }
    let var = |k: &str| std::env::var_os(k).map(PathBuf::from);
    if cfg!(target_os = "macos") {
        var("HOME")
            .unwrap_or_default()
            .join("Library/Application Support")
            .join(APP_ID)
    } else if cfg!(windows) {
        var("APPDATA").unwrap_or_default().join(APP_ID)
    } else {
        var("XDG_DATA_HOME")
            .or_else(|| var("HOME").map(|h| h.join(".local/share")))
            .unwrap_or_default()
            .join(APP_ID)
    }
}

fn run(url: &str) -> Result<String, review::ReviewError> {
    let dir = data_dir();
    let settings = Settings::load(&dir)?.ok_or_else(|| {
        review::ReviewError::Invalid(format!("no settings found in {}", dir.display()))
    })?;
    let creds = Credentials::system(Box::new(KeychainStore::new()));
    let token = creds.require(&settings.server_url)?;
    eprintln!("using the token from {:?}", token.source);
    let name = if cfg!(windows) {
        "call-trail-askpass.exe"
    } else {
        "call-trail-askpass"
    };
    let helper = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(name)))
        .unwrap_or_else(|| PathBuf::from(name));
    let cache = RepoCache::new(dir.join("repos"), Some(Askpass { helper }));
    let host = GitLab::new(&settings.server_url, &token.token)?;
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
