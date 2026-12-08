use worth_store_testkit_store::child_process::{LOCATOR_ENV, ROLE_ENV, ROOT_ENV};
use worth_store_testkit_store::physical_record_journeys::residency_writeback_fresh_reopen;

use std::path::Path;

const CHILD_TEST: &str = "process::store::physical_record_journeys::residency_writeback_fresh_reopen::child_process::writeback_child_role";

pub(super) fn run_child(role: &str, root: &Path, locator: Option<&str>) -> String {
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", CHILD_TEST, "--nocapture"])
        .env(ROLE_ENV, role)
        .env(ROOT_ENV, root);
    if let Some(locator) = locator {
        command.env(LOCATOR_ENV, locator);
    }
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "child {role} failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn writeback_child_role() {
    let Ok(role) = std::env::var(ROLE_ENV) else {
        return;
    };
    let root = std::path::PathBuf::from(std::env::var_os(ROOT_ENV).expect("child root"));
    match role.as_str() {
        "physical_writeback_writer" => residency_writeback_fresh_reopen::writer(&root),
        "physical_writeback_observer" => residency_writeback_fresh_reopen::observer(
            &root,
            &std::env::var(LOCATOR_ENV).expect("writer digest"),
        ),
        "physical_writeback_reopener" => residency_writeback_fresh_reopen::reopener(
            &root,
            &std::env::var(LOCATOR_ENV).expect("writer locator"),
        ),
        _ => panic!("unknown physical writeback child role: {role}"),
    }
}
