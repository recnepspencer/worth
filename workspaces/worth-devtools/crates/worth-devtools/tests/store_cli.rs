use std::{fs, process::Command};

use serde_json::Value;

#[test]
fn store_commands_refuse_a_retired_wal_without_changing_it() {
    let store = tempfile::tempdir().unwrap();
    let wal = store.path().join("wal");
    fs::create_dir(&wal).unwrap();
    let segment = wal.join("segment-1-generation-1.wal");
    let retired = b"WORTHWAL\x01\x00";
    fs::write(&segment, retired).unwrap();

    for (command, options) in [
        ("inspect", &[][..]),
        ("verify", &["--max-memory-mb", "1"]),
        ("blobs", &["--verify-chunks"]),
        ("recover", &["--dry-run"]),
    ] {
        let result = Command::new(env!("CARGO_BIN_EXE_worth-devtools"))
            .args(["store", command])
            .arg(store.path())
            .args(options)
            .arg("--json")
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(1));
        let report: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(report["event"], "refused");
        assert_eq!(report["data"]["code"], "UnsupportedFormatVersion");
        assert_eq!(fs::read(&segment).unwrap(), retired);
    }
}
