use super::*;
use crate::physical_runtime::{FilesystemMediaAdmission, PhysicalRuntimeAdmission, PhysicalStore};
use worth_store_physical_backend::FilesystemAccessPosture;
use worth_store_physical_format::{RecordArtifactFile, RecordFrameCoordinate};

#[test]
fn an_existing_arena_file_cannot_authorize_an_allocated_range_write() {
    let root = tempfile::tempdir().unwrap();
    let runtime = PhysicalStore::admit(
        PhysicalRuntimeAdmission::new(worth_execution::MonotonicClock::system(), root.path())
            .unwrap(),
    )
    .unwrap();
    let worth_proof::TransitionOutcome::Success(media) = runtime
        .try_admit_filesystem_media(FilesystemMediaAdmission::production(
            FilesystemAccessPosture::CoordinatedServiceAccount,
        ))
        .into_raw()
    else {
        panic!("filesystem admission")
    };
    let tree = PhysicalRecordArtifactTree::new(media.record_serving_media());
    let coordinate =
        RecordFrameCoordinate::new(RecordArtifactFile::ExtentArena { arena: 1 }, 0, 4).unwrap();
    std::fs::create_dir_all(root.path().join("families/records/arenas")).unwrap();
    let path = tree.artifact(coordinate.artifact());
    media
        .record_serving_media()
        .artifact_tree()
        .write_new(&path, b"data")
        .unwrap();
    assert!(
        tree.file_exists(coordinate.artifact()).unwrap(),
        "the untracked file exists"
    );
    assert!(!writes_existing_allocated_range(&tree, coordinate, None));
}
