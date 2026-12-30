//! Helper for `GIT_ASKPASS`: git runs it with the prompt as the only argument and reads the
//! answer from stdout. The token comes from the same sources as the app (saved in the
//! Keychain, `GITLAB_TOKEN`, the `glab` login), so it is never written to a file.

use std::process::ExitCode;

use review::credentials::{Credentials, server_from_prompt};
use review::secrets::KeychainStore;

fn main() -> ExitCode {
    let prompt = std::env::args().nth(1).unwrap_or_default();
    let lower = prompt.to_lowercase();
    if lower.starts_with("username") {
        println!("oauth2");
        return ExitCode::SUCCESS;
    }
    if lower.starts_with("password") {
        let Some(server) = server_from_prompt(&prompt) else {
            return ExitCode::from(1);
        };
        let creds = Credentials::system(Box::new(KeychainStore::new()));
        return match creds.resolve(&server) {
            Some(t) => {
                println!("{}", t.token);
                ExitCode::SUCCESS
            }
            None => ExitCode::from(1),
        };
    }
    ExitCode::from(1)
}
