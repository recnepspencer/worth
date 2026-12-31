//! The offline store commands read a real directory home through the
//! store's own open sequence, report what it holds, and leave every byte
//! of the directory as it was.

use worth_devtools::{CheckStatus, Error, StoreDirectory};
use worth_query_open::FsMedia;

use super::fixture::{cli, closed_directory_home, open_on, snapshot, TempDir, HOME};

fn path(dir: &TempDir) -> &str {
    dir.0.to_str().expect("a UTF-8 path")
}

#[test]
fn inspect_reports_recovery_wal_pages_and_blobs_of_a_closed_home() {
    let dir = TempDir::new("inspect");
    let length = closed_directory_home(&dir);
    let report = StoreDirectory::new(&dir.0).inspect().expect("inspects");
    assert_eq!(report.recovery.home, HOME.to_string());
    assert_eq!(
        (
            report.recovery.truncated_tail_bytes,
            report.recovery.records_after_checkpoint
        ),
        (0, 0)
    );
    assert!(
        report.manifest_bytes > 0 && !report.wal_segments.is_empty(),
        "{report:?}"
    );
    assert!(
        report.pages > 0 && report.page_bytes > 0 && report.page_roots > 0,
        "{report:?}"
    );
    let blobs = &report.blobs;
    let sizes: Vec<u64> = blobs.blobs.iter().map(|blob| blob.bytes).collect();
    assert_eq!(sizes, [length]);
    assert_eq!(
        (blobs.chunks, blobs.logical_bytes, blobs.chunk_bytes),
        (2, length, length)
    );
    assert_eq!(
        (
            blobs.orphan_chunks,
            blobs.staged_leases.len(),
            blobs.quarantined
        ),
        (0, 0, 0)
    );

    let (code, json) = cli(&["store", "inspect", path(&dir), "--json"]);
    assert_eq!(code, 0, "{json}");
    assert!(
        json.contains(&format!("\"recovery\":{{\"home\":\"{HOME}\"")),
        "{json}"
    );
    let (code, text) = cli(&["store", "blobs", path(&dir)]);
    assert_eq!(code, 0);
    assert!(text.contains(&format!("logical_bytes: {length}")), "{text}");
}

#[test]
fn verify_passes_every_check_of_a_cleanly_closed_home() {
    let dir = TempDir::new("verify");
    closed_directory_home(&dir);
    let report = StoreDirectory::new(&dir.0).verify().expect("verifies");
    let checks: Vec<(&str, CheckStatus)> = report
        .checks
        .iter()
        .map(|check| (check.name, check.status))
        .collect();
    let pass = CheckStatus::Pass;
    assert_eq!(
        checks,
        [
            ("manifest", pass),
            ("wal", pass),
            ("pages", pass),
            ("blobs", pass)
        ]
    );
    assert!(report.passed());
    let (code, json) = cli(&["store", "verify", path(&dir), "--json"]);
    assert_eq!(code, 0, "{json}");
    assert!(json.starts_with("{\"passed\":true"), "{json}");
}

#[test]
fn recover_dry_run_reports_the_next_epoch_and_changes_nothing() {
    let dir = TempDir::new("recover");
    closed_directory_home(&dir);
    let before = snapshot(&dir.0);
    let report = StoreDirectory::new(&dir.0)
        .recover_dry_run()
        .expect("dry-runs");
    assert_eq!(
        report.next_epoch,
        report.recovery.epoch + 1,
        "every open reserves a fresh epoch"
    );
    assert!(report.directory_untouched);
    let (code, json) = cli(&["store", "recover", path(&dir), "--dry-run", "--json"]);
    assert_eq!(code, 0, "{json}");
    assert!(
        json.contains("\"epoch_advances\":true") && json.contains("\"directory_untouched\":true"),
        "{json}"
    );
    assert_eq!(
        snapshot(&dir.0),
        before,
        "the directory's bytes are the same"
    );
}

#[test]
fn every_offline_command_leaves_the_directory_byte_identical() {
    let dir = TempDir::new("untouched");
    closed_directory_home(&dir);
    let before = snapshot(&dir.0);
    for command in ["inspect", "verify", "blobs", "scrub"] {
        let (code, output) = cli(&["store", command, path(&dir), "--json"]);
        assert_eq!(code, 0, "{command}: {output}");
        assert_eq!(
            snapshot(&dir.0),
            before,
            "`store {command}` changed the directory"
        );
    }
}

#[test]
fn scrub_checks_every_chunk_in_steps_bounded_by_bytes() {
    let dir = TempDir::new("scrub");
    closed_directory_home(&dir);
    let store = StoreDirectory::new(&dir.0);
    let one_chunk = store.scrub(64 * 1024).expect("scrubs");
    let checked: Vec<u64> = one_chunk
        .steps
        .iter()
        .map(|step| step.chunks_checked)
        .collect();
    assert_eq!((one_chunk.max_chunks_per_step, checked), (1, vec![1, 1]));
    assert!(one_chunk.clean() && one_chunk.pages_checked > 0);
    let one_step = store.scrub(1 << 20).expect("scrubs");
    assert_eq!(one_step.steps.len(), 1);
    let (code, json) = cli(&[
        "store",
        "scrub",
        path(&dir),
        "--json",
        "--max-bytes-per-step",
        "65536",
    ]);
    assert_eq!(code, 0, "{json}");
    assert!(
        json.starts_with("{\"clean\":true,\"max_chunks_per_step\":1"),
        "{json}"
    );
}

#[test]
fn the_cli_refuses_a_real_recovery_and_a_directory_without_a_store() {
    let dir = TempDir::new("refusals");
    closed_directory_home(&dir);
    assert_eq!(
        cli(&["store", "recover", path(&dir)]).0,
        2,
        "recovery runs only as a dry run"
    );
    assert_eq!(cli(&["store", "inspect"]).0, 2, "a path is required");
    let empty = dir.0.join("empty");
    std::fs::create_dir_all(&empty).expect("creates");
    assert_eq!(
        cli(&["store", "inspect", empty.to_str().expect("UTF-8")]).0,
        2,
        "no manifest, no store"
    );
    assert!(StoreDirectory::new(&empty).inspect().is_err());
    assert_eq!(snapshot(&empty), Vec::new(), "nothing was created");
}

#[test]
fn offline_commands_refuse_a_directory_a_live_home_holds() {
    let dir = TempDir::new("live");
    closed_directory_home(&dir);
    let home = open_on(FsMedia::open(&dir.0).expect("directory media"));
    let refused = StoreDirectory::new(&dir.0).inspect();
    assert!(
        matches!(&refused, Err(Error::Store(error)) if **error == worth_store::Error::WriterLocked),
        "{refused:?}"
    );
    assert_eq!(
        cli(&["store", "verify", path(&dir)]).0,
        2,
        "a live home is no state to verify"
    );
    home.close().expect("closes");
    drop(home);
    let inspected = StoreDirectory::new(&dir.0).inspect();
    assert!(
        inspected.is_ok(),
        "a released home inspects again: {inspected:?}"
    );
}

#[test]
fn error_source_exposes_wrapped_store_and_host_errors() {
    use std::error::Error as StdError;
    let store = Error::from(worth_store::Error::ReadOnlySnapshot);
    assert!(
        store.source().is_some(),
        "Store error must expose .source()"
    );
    assert!(store.to_string().contains("read-only snapshot"));
    let host = Error::from(worth_query_host::Error::foreign_view());
    assert!(host.source().is_some(), "Host error must expose .source()");
    assert!(Error::Poisoned.source().is_none());
}
