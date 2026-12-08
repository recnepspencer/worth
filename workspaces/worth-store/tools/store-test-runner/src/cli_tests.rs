use std::process::ExitCode;

use super::run_cli;

fn invoke(arguments: &[&str]) -> (ExitCode, String, String) {
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let status = run_cli(
        arguments
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect(),
        &mut stdout,
        &mut stderr,
    );
    (
        status,
        String::from_utf8(stdout).unwrap(),
        String::from_utf8(stderr).unwrap(),
    )
}

#[test]
fn global_help_succeeds_on_stdout() {
    let (status, stdout, stderr) = invoke(&["--help"]);
    assert_eq!(status, ExitCode::SUCCESS);
    assert!(stdout.starts_with("usage: store-test-runner"));
    assert!(stderr.is_empty());
}

#[test]
fn unknown_command_fails_on_stderr() {
    let (status, stdout, stderr) = invoke(&["definitely-not-a-command"]);
    assert_eq!(status, ExitCode::FAILURE);
    assert!(stdout.is_empty());
    assert!(stderr.contains("unknown command `definitely-not-a-command`"));
    assert!(stderr.contains("usage: store-test-runner"));
}

#[test]
fn structural_lane_rejects_sharding_before_execution() {
    let (status, _, stderr) = invoke(&[
        "ci",
        "--partition",
        "structural",
        "--shard-index",
        "0",
        "--shard-count",
        "2",
        "--list",
    ]);
    assert_eq!(status, ExitCode::FAILURE);
    assert!(stderr.contains("structural partition is not shardable"));
}

#[test]
fn list_displays_the_direct_plan_without_running_tests() {
    let (status, stdout, stderr) = invoke(&["smoke", "--list"]);
    assert_eq!(status, ExitCode::SUCCESS);
    assert!(stdout.contains("smoke::worth-store"));
    assert!(stdout.contains("cargo nextest run"));
    assert!(!stdout.contains("run: "));
    assert!(stderr.is_empty());
}
