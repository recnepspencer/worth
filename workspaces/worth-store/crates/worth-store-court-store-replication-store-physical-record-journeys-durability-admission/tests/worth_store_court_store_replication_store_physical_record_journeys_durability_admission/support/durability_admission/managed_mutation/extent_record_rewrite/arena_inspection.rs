use std::path::Path;

use serde_json::Value;
use worth_store_test_support::STORE_INSPECTOR;

pub(crate) fn recover_dry_run(root: &Path) -> Value {
    let executable = STORE_INSPECTOR
        .path()
        .expect("runner must prebuild worth-store-inspect");
    let output = std::process::Command::new(executable)
        .arg("recover")
        .arg(root)
        .args(["--dry-run", "--json"])
        .output()
        .expect("run worth-store-inspect");
    assert!(
        output.status.success(),
        "recovery dry run for {} failed: {} {}",
        root.display(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    let mut report: Value = serde_json::from_slice(&output.stdout).expect("inspector JSON");
    assert_eq!(report["event"], "recovery_dry_run");
    assert_eq!(report["data"]["bytes_written"], 0);
    report["data"].take()
}
