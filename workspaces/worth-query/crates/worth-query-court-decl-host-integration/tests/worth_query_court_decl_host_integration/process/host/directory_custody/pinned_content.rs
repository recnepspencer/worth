use std::num::NonZeroUsize;

use worth_execution::{CancellationToken, ExecutionRequest, SerialRequest};
use worth_harness::tooling::fixture_path::unique_path;
use worth_query_host::facade::{
    application_entry::WorthQueryApplicationHistorySelectionDenial,
    audit::WorthQuerySessionHistoricalSnapshotDenial, storage::PhysicalReclaimBudget,
    DEFAULT_HOST_EXECUTION_POLICY,
};

use super::{put, Directory, ReadBytes, ENTRY};

#[test]
fn pinned_content_reads_original_bytes_after_directory_checkpoint_and_reclamation() {
    let path = unique_path("directory-pinned-content");
    let directory = Directory::open(&path, true).unwrap();
    let session = directory.session();
    let original = b"original content\x00\xff";
    let written = session.run_with_key(put(original), &1).unwrap();
    let pin = session.pin_snapshot().unwrap();
    assert_eq!(pin.selected_commit(), written.revision());
    let original_revision = *written.revision();
    drop(written);

    // Move beyond the ordinary undo window while the original root is held.
    for key in 2_u64..=9 {
        session.run_with_key(put(&key.to_le_bytes()), &key).unwrap();
    }

    checkpoint_and_reclaim(&directory);
    assert_eq!(
        pin.read::<ReadBytes>(&ENTRY, &()).unwrap().as_slice(),
        original
    );
    assert_eq!(
        session.read::<ReadBytes>(&ENTRY, &()).unwrap().as_slice(),
        &9_u64.to_le_bytes()
    );

    drop(pin);
    // A subsequent publication can settle retirement of the released basis.
    for key in 10_u64..=11 {
        session.run_with_key(put(&key.to_le_bytes()), &key).unwrap();
    }
    checkpoint_and_reclaim(&directory);
    assert!(matches!(
        session.snapshot_at_recorded_commit(original_revision, NonZeroUsize::new(32).unwrap()),
        Err(WorthQuerySessionHistoricalSnapshotDenial::History(
            WorthQueryApplicationHistorySelectionDenial::CommitUnavailable
        ))
    ));
    assert_eq!(
        session.read::<ReadBytes>(&ENTRY, &()).unwrap().as_slice(),
        &11_u64.to_le_bytes()
    );
    drop(session);
    directory.close();
}

fn checkpoint_and_reclaim(directory: &Directory) {
    let storage = directory.home.storage();
    let media = storage.media_counter_observer().unwrap();
    let deleted_before = media.snapshot().deletions();
    directory
        .home
        .checkpoint(DEFAULT_HOST_EXECUTION_POLICY)
        .unwrap();
    let request = SerialRequest::from_policy(
        &DEFAULT_HOST_EXECUTION_POLICY,
        CancellationToken::new(),
        None,
    );
    let pass = storage
        .reclaim_within_budget(
            &ExecutionRequest::serial(&request),
            PhysicalReclaimBudget::new(64, 64 << 20),
        )
        .unwrap()
        .unwrap();
    // A checkpoint also runs bounded reclamation. Count its media removals
    // as well as space returned by the explicit follow-up pass.
    assert!(
        media.snapshot().deletions() > deleted_before || pass.retired_bytes > 0,
        "{pass:?}"
    );
}
