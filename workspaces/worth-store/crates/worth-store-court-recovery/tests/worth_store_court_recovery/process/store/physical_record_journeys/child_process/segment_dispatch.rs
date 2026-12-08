//! Fresh-process segment and manifest-scale observers.
use std::{path::Path, process::Command};

use worth_store_testkit_store::{
    child_process::{LOCATOR_ENV, ROLE_ENV, ROOT_ENV},
    physical_record_journeys::{child_process, serving_from_open},
};

const CHILD_TEST: &str =
    "process::store::physical_record_journeys::child_process::segment_dispatch::physical_record_child_role";

pub(crate) fn run_child(role: &str, root: &Path, locator: &str) -> String {
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", CHILD_TEST, "--nocapture"])
        .env(ROLE_ENV, role)
        .env(ROOT_ENV, root)
        .env(LOCATOR_ENV, locator)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "child {role} failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn physical_record_child_role() {
    if std::env::var(ROLE_ENV).as_deref() == Ok("segment_reader") {
        let root = std::path::PathBuf::from(std::env::var_os(ROOT_ENV).unwrap());
        child_process::segment_reader(serving_from_open(&root));
    } else {
        child_process::dispatch_child();
    }
}
