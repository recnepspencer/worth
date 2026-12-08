//! Child roles for reopening a checkpointed Store during maintenance.
use std::{path::Path, process::Command};

use worth_store_testkit_store::child_process::{LOCATOR_ENV, ROLE_ENV, ROOT_ENV};
use worth_store_testkit_store::physical_record_journeys::maintenance_interference;

const CHILD: &str = "process::store::physical_record_journeys::maintenance_interference::child_process::physical_record_child_role";

pub(super) fn run_child(role: &str, root: &Path, generation: u64) -> String {
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", CHILD, "--nocapture"])
        .env(ROLE_ENV, role)
        .env(ROOT_ENV, root)
        .env(LOCATOR_ENV, generation.to_string())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "maintenance child {role} failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn physical_record_child_role() {
    let Ok(role) = std::env::var(ROLE_ENV) else {
        return;
    };
    let root = std::path::PathBuf::from(std::env::var_os(ROOT_ENV).expect("child root"));
    match role.as_str() {
        "interference_baseline_reopener" => maintenance_interference::reopen::serving_child(&root),
        "interference_canonical_child" => {
            maintenance_interference::canonical::canonical_child(&root)
        }
        _ => panic!("unknown maintenance-interference child role: {role}"),
    }
}
