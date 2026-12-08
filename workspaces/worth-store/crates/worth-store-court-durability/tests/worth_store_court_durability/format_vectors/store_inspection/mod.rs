use std::ffi::OsString;
use std::fs;
use std::path::Path;

use serde_json::{json, Value};
use worth_store_inspect::run_cli;

mod fixture;

#[test]
fn all_commands_observe_closed_media_without_writing() {
    let store = fixture::Store::new();
    let before = store.fingerprint();
    let inventory = execute(store.path(), "inspect", &[]);
    assert_eq!(inventory["event"], "inventory");
    assert_eq!(inventory["data"]["selected_records"], 1);
    assert_eq!(inventory["data"]["wal"]["frames"], 1);
    assert_eq!(
        execute(store.path(), "blobs", &["--verify-chunks"])["event"],
        "blob_summary"
    );
    let dry_run = execute(store.path(), "recover", &["--dry-run"]);
    assert_eq!(dry_run["data"]["bytes_written"], 0);
    assert_eq!(dry_run["data"]["sealed_wal"]["frames"], 1);
    assert_eq!(store.fingerprint(), before);
}

#[test]
fn verification_resumes_matching_media_and_refuses_a_stale_cursor() {
    let store = fixture::Store::new();
    let before = store.fingerprint();
    let verified = execute(store.path(), "verify", &["--max-memory-mb", "1"]);
    assert_eq!(verified["event"], "verified");
    assert_eq!(verified["data"]["records_verified"], 1);
    let cursor_dir = tempfile::tempdir().unwrap();
    let cursor = cursor_dir.path().join("cursor.json");
    let mut progress = verified.clone();
    progress["event"] = json!("progress");
    progress["data"]["cursor"]["records_complete"] = json!(0);
    fs::write(&cursor, format!("{progress}\n{verified}\n")).unwrap();
    let options = ["--resume", cursor.to_str().unwrap(), "--max-memory-mb", "1"];
    assert_eq!(execute(store.path(), "verify", &options), verified);
    assert_eq!(store.fingerprint(), before);

    fs::write(
        store.path().join("new-unselected-artifact"),
        b"changed inventory",
    )
    .unwrap();
    assert_refusal(store.path(), "verify", &options, "InvalidCursor");
    let mut invalid = verified;
    invalid["data"]["cursor"]["records_complete"] = json!(2);
    fs::remove_file(store.path().join("new-unselected-artifact")).unwrap();
    fs::write(&cursor, serde_json::to_vec(&invalid).unwrap()).unwrap();
    assert_refusal(store.path(), "verify", &options, "InvalidCursor");
}

#[test]
fn retired_wal_and_schema_twelve_are_refused_without_writing() {
    let wal = fixture::Store::new();
    fs::write(wal.wal(), b"WORTHWAL\x01\x00").unwrap();
    let before = wal.fingerprint();
    assert_refusal(wal.path(), "verify", &[], "UnsupportedFormatVersion");
    assert_eq!(wal.fingerprint(), before);

    let schema = fixture::Store::new();
    let path = schema.path().join("families/records/bootstrap.catalog");
    let mut bytes = fs::read(&path).unwrap();
    bytes[9] = 12;
    fs::write(path, bytes).unwrap();
    let before = schema.fingerprint();
    assert_refusal(schema.path(), "verify", &[], "UnsupportedFormatVersion");
    assert_eq!(schema.fingerprint(), before);
}

#[test]
fn damaged_page_and_wal_are_refused_without_writing() {
    for artifact in [fixture::PAGE, fixture::WAL] {
        let store = fixture::Store::new();
        let path = store.path().join(artifact);
        let mut bytes = fs::read(&path).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        fs::write(path, bytes).unwrap();
        let before = store.fingerprint();
        assert_refusal(store.path(), "verify", &[], "DamagedArtifact");
        assert_eq!(store.fingerprint(), before);
    }
}

#[test]
fn an_empty_wal_segment_is_refused_without_writing() {
    let store = fixture::Store::new();
    fs::write(store.wal(), []).unwrap();
    let before = store.fingerprint();
    assert_refusal(store.path(), "verify", &[], "DamagedArtifact");
    assert_eq!(store.fingerprint(), before);
}

#[test]
fn hardlinked_wal_is_refused_before_decoding_the_target() {
    let store = fixture::Store::new();
    let outside = tempfile::tempdir().unwrap();
    let target = outside.path().join("private");
    fs::write(&target, b"WORTHWAL\x01\x00").unwrap();
    fs::remove_file(store.wal()).unwrap();
    fs::hard_link(&target, store.wal()).unwrap();
    assert_refusal(store.path(), "verify", &[], "UntrustedMedia");
    assert_eq!(fs::read(target).unwrap(), b"WORTHWAL\x01\x00");
}

#[cfg(any(unix, windows))]
#[test]
fn symlinked_wal_is_refused_before_decoding_the_target() {
    let store = fixture::Store::new();
    let outside = tempfile::tempdir().unwrap();
    let target = outside.path().join("private");
    fs::write(&target, b"WORTHWAL\x01\x00").unwrap();
    fs::remove_file(store.wal()).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&target, store.wal()).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_file(&target, store.wal()).unwrap();
    assert_refusal(store.path(), "verify", &[], "UntrustedMedia");
    assert_eq!(fs::read(target).unwrap(), b"WORTHWAL\x01\x00");
}

#[test]
fn a_selector_written_ahead_of_the_catalog_stays_unpublished() {
    let store = fixture::Store::new();
    store.write_root_selectors(2, Some(1));
    let before = store.fingerprint();
    let data = &execute(store.path(), "inspect", &[])["data"];
    assert_eq!(data["root_generation"], 1);
    assert_eq!(data["selectors"]["current_generation"], 2);
    assert_eq!(data["selectors"]["previous_generation"], 1);
    assert_eq!(store.fingerprint(), before);
}

#[test]
fn verification_refuses_selectors_disjoint_from_the_catalog_or_linked_forward() {
    for (current, previous) in [(3, Some(2)), (2, None), (1, Some(2))] {
        let store = fixture::Store::new();
        store.write_root_selectors(current, previous);
        assert_refusal(store.path(), "verify", &[], "DamagedArtifact");
    }
}

#[cfg(any(unix, windows))]
#[test]
fn a_symlink_above_the_store_or_cursor_resolves_without_admitting_a_linked_store() {
    #[cfg(unix)]
    use std::os::unix::fs::symlink as symlink_dir;
    #[cfg(unix)]
    use std::os::unix::fs::symlink as symlink_file;
    #[cfg(windows)]
    use std::os::windows::fs::{symlink_dir, symlink_file};

    let store = fixture::Store::new();
    let verified = execute(store.path(), "verify", &[]);
    let outside = tempfile::tempdir().unwrap();
    let parent = store.path().parent().unwrap();
    let ancestor = outside.path().join("store-parent");
    symlink_dir(parent, &ancestor).unwrap();
    let through_ancestor = ancestor.join(store.path().file_name().unwrap());
    let linked_root = outside.path().join("linked-store");
    symlink_dir(store.path(), &linked_root).unwrap();
    assert_refusal(&linked_root, "verify", &[], "UntrustedMedia");

    let cursor_dir = tempfile::tempdir().unwrap();
    let saved_cursor = cursor_dir.path().join("cursor.json");
    fs::write(&saved_cursor, verified.to_string()).unwrap();
    let linked_cursor = outside.path().join("linked-cursor.json");
    symlink_file(&saved_cursor, &linked_cursor).unwrap();
    assert_refusal(
        store.path(),
        "verify",
        &["--resume", linked_cursor.to_str().unwrap()],
        "UntrustedMedia",
    );
    let cursor_link = outside.path().join("cursor-parent");
    symlink_dir(cursor_dir.path(), &cursor_link).unwrap();
    let cursor = cursor_link.join("cursor.json");
    assert_eq!(execute(&through_ancestor, "verify", &[]), verified);
    assert_eq!(
        execute(
            store.path(),
            "verify",
            &["--resume", cursor.to_str().unwrap()]
        ),
        verified
    );
}

#[cfg(unix)]
#[test]
fn a_parent_component_above_the_store_resolves_at_admission() {
    let store = fixture::Store::new();
    let path = store
        .path()
        .join("..")
        .join(store.path().file_name().unwrap());
    assert_eq!(execute(&path, "verify", &[])["event"], "verified");
}

#[test]
fn dry_run_distinguishes_a_torn_wal_tail_and_requires_an_explicit_flag() {
    let store = fixture::Store::new();
    let path = store.wal();
    let mut bytes = fs::read(&path).unwrap();
    bytes.extend_from_slice(b"WRST");
    fs::write(path, bytes).unwrap();
    let before = store.fingerprint();
    assert_refusal(store.path(), "verify", &[], "DamagedArtifact");
    assert_eq!(
        execute(store.path(), "recover", &["--dry-run"])["data"]["would_discard_tail_bytes"],
        4
    );
    assert_eq!(invoke(store.path(), "recover", &[]).0, 2);
    assert_eq!(store.fingerprint(), before);
}

fn assert_refusal(path: &Path, command: &str, options: &[&str], code: &str) {
    let (status, output, diagnostics) = invoke(path, command, options);
    assert_eq!(status, 1, "{output} {diagnostics}");
    assert_eq!(
        serde_json::from_str::<Value>(&output).unwrap()["data"]["code"],
        code
    );
    assert!(!output.contains(&path.to_string_lossy().into_owned()));
}

fn execute(path: &Path, command: &str, options: &[&str]) -> Value {
    let (status, output, diagnostics) = invoke(path, command, options);
    assert_eq!(status, 0, "{output} {diagnostics}");
    serde_json::from_str(output.lines().last().unwrap()).unwrap()
}

fn invoke(path: &Path, command: &str, options: &[&str]) -> (i32, String, String) {
    let args = [
        OsString::from(command),
        path.as_os_str().to_owned(),
        OsString::from("--json"),
    ]
    .into_iter()
    .chain(options.iter().map(OsString::from));
    let (mut output, mut diagnostics) = (Vec::new(), Vec::new());
    let status = run_cli(args, &mut output, &mut diagnostics);
    (
        status,
        String::from_utf8(output).unwrap(),
        String::from_utf8(diagnostics).unwrap(),
    )
}
