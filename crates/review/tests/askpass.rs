use std::process::Command;

fn run(prompt: &str, env: &[(&str, &str)]) -> std::process::Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_call-trail-askpass"));
    c.arg(prompt)
        .env_remove("GITLAB_TOKEN")
        .env_remove("GITLAB_ACCESS_TOKEN");
    c.env_remove("GITLAB_HOST");
    for (k, v) in env {
        c.env(k, v);
    }
    c.output().unwrap()
}

const PASSWORD: &str = "Password for 'https://oauth2@askpass-test.invalid': ";

#[test]
fn askpass_prints_username_for_username_prompt() {
    let out = run("Username for 'https://gitlab.example.com': ", &[]);
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "oauth2");
}

#[test]
fn askpass_answers_a_password_prompt_from_the_environment() {
    let out = run(PASSWORD, &[("GITLAB_TOKEN", "tok-123")]);
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "tok-123");
}

#[test]
fn askpass_fails_without_a_token_and_for_unknown_prompts() {
    // PATH is emptied so a real glab login cannot answer for the test host
    let out = run(PASSWORD, &[("PATH", "/nonexistent")]);
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(!run("Something else: ", &[]).status.success());
    assert!(!run("Password: ", &[("GITLAB_TOKEN", "t")]).status.success());
}
