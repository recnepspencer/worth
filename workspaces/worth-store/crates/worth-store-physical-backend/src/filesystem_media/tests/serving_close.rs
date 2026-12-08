use std::sync::mpsc;
use std::time::Duration;

use super::super::*;
use worth_proof::TransitionOutcome;

fn qualified(root: &std::path::Path) -> QualifiedFilesystemMedia {
    let request = FilesystemQualificationRequest::certification(
        root,
        FilesystemAccessPosture::CoordinatedServiceAccount,
    );
    match FilesystemMediaOwner::qualify(request).into_raw() {
        TransitionOutcome::Success(media) => media,
        _ => panic!("qualification failed"),
    }
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "category: storage-owner unit test; purpose: race a blocked shared-view operation against the sole serving closer; lexical counts: std::thread::spawn=2"
)]
fn closing_serving_media_releases_waiting_shared_view_operations() {
    let parent = tempfile::tempdir().unwrap();
    let serving = qualified(&parent.path().join("store")).into_serving();
    let view = serving.shared_view();
    let tree = view.artifact_tree();
    let artifact = ArtifactTreeDirectory::staging().file("streaming").unwrap();
    let stream = tree.create_new_file(&artifact).unwrap();

    let contender = serving.shared_view();
    let (operation_tx, operation_rx) = mpsc::channel();
    let mutation = std::thread::spawn(move || {
        let outcome = contender.artifact_tree().remove_file_durably(&artifact);
        operation_tx.send(outcome).unwrap();
    });
    view.artifact_tree_owner()
        .unwrap()
        .wait_until_artifact_mutation_is_contended();

    let (close_tx, close_rx) = mpsc::channel();
    let close = std::thread::spawn(move || close_tx.send(serving.close()).unwrap());
    let outcome = operation_rx.recv_timeout(Duration::from_secs(5));
    let release = close_rx.recv_timeout(Duration::from_secs(5));
    // Keep the reservation alive until both observations have been made.
    drop(stream);
    assert_eq!(
        outcome.unwrap().unwrap_err().kind(),
        ArtifactTreeFailureKind::DeniedBeforeEffect,
    );
    assert_eq!(release.unwrap(), OwnershipReleaseOutcome::Released);
    mutation.join().unwrap();
    close.join().unwrap();
}

#[test]
fn retained_media_views_deny_operations_after_close_without_disk_io() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("store");
    let serving = qualified(&root).into_serving();
    let view = serving.shared_view();
    let tree = view.artifact_tree();
    let staging = ArtifactTreeDirectory::staging();
    let existing = staging.file("existing").unwrap();
    let absent = staging.file("absent").unwrap();
    let mut file = tree.create_new_file(&existing).unwrap();
    file.write_chunk(b"before close").unwrap();

    assert_eq!(serving.close(), OwnershipReleaseOutcome::Released);
    let counters = view.counters();
    for failure in [
        tree.read_bounded(&existing, 100).unwrap_err(),
        tree.remove_file_durably(&existing).unwrap_err(),
        tree.write_new(&absent, b"after close").unwrap_err(),
        file.write_chunk(b"after close").unwrap_err(),
    ] {
        assert_eq!(failure.kind(), ArtifactTreeFailureKind::DeniedBeforeEffect);
        assert_eq!(failure.io_kind(), None);
    }
    assert_eq!(view.counters(), counters);
    assert_eq!(
        std::fs::read(root.join("staging/existing")).unwrap(),
        b"before close"
    );
    assert!(!root.join("staging/absent").exists());
    drop(file);
    assert_eq!(
        std::sync::Arc::into_inner(view)
            .unwrap_or_else(|| panic!("one remaining qualified view"))
            .close(),
        OwnershipReleaseOutcome::Released
    );
}
