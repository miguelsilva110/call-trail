use std::process::Command;

fn run(prompt: &str) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_call-trail-askpass"))
        .arg(prompt)
        .env_remove("CALL_TRAIL_KEYCHAIN_KEY")
        .output()
        .unwrap()
}

#[test]
fn askpass_prints_username_for_username_prompt() {
    let out = run("Username for 'https://gitlab.example.com': ");
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "oauth2");
}

#[test]
fn askpass_fails_without_key_and_for_unknown_prompts() {
    assert!(
        !run("Password for 'https://oauth2@gitlab.example.com': ")
            .status
            .success()
    );
    assert!(!run("Something else: ").status.success());
}
