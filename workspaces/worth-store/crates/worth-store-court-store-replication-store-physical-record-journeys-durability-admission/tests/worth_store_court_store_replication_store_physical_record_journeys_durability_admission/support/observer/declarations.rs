use std::{
    path::Path,
    process::{Command, Stdio},
};

pub(crate) fn verify(root: &Path) -> (u32, serde_json::Value) {
    let binary = worth_store_test_support::STORE_INSPECTOR
        .path()
        .expect("runner prebuilds the standalone inspector");
    let child = Command::new(binary)
        .arg("verify")
        .arg(root)
        .arg("--json")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let process_id = child.id();
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        output.status.success(),
        "inspector refused the courtroom store: {stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let summary: serde_json::Value = serde_json::from_str(stdout.lines().last().unwrap()).unwrap();
    assert_eq!(summary["event"], "verified");
    (process_id, summary["data"].clone())
}
