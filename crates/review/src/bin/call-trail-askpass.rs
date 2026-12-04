//! Helper for `GIT_ASKPASS`: git runs it with the prompt as the only argument and reads the
//! answer from stdout. The token comes from the Keychain, so it is never written to a file.

use std::process::ExitCode;

use review::secrets::{KeychainStore, SecretStore};

fn main() -> ExitCode {
    let prompt = std::env::args().nth(1).unwrap_or_default().to_lowercase();
    if prompt.starts_with("username") {
        println!("oauth2");
        return ExitCode::SUCCESS;
    }
    if prompt.starts_with("password") {
        let Ok(key) = std::env::var("CALL_TRAIL_KEYCHAIN_KEY") else {
            return ExitCode::from(1);
        };
        return match KeychainStore::new().get(&key) {
            Ok(Some(token)) => {
                println!("{token}");
                ExitCode::SUCCESS
            }
            _ => ExitCode::from(1),
        };
    }
    ExitCode::from(1)
}
