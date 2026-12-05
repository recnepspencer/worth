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
    let arenas = super::super::arena_presence::ExtentArenaPresence::new();
    assert!(
        arenas.exists(coordinate.artifact(), || true),
        "even when remembered"
    );
    assert!(!writes_existing_allocated_range(
        &arenas, &tree, coordinate, None
    ));
}

#[test]
fn an_arena_seen_on_media_is_probed_once_until_its_removal() {
    let arenas = super::super::arena_presence::ExtentArenaPresence::new();
    let arena = RecordArtifactFile::ExtentArena { arena: 7 };
    let probes = std::cell::Cell::new(0);
    let probe = |present| {
        let probes = &probes;
        move || {
            probes.set(probes.get() + 1);
            present
        }
    };
    assert!(!arenas.exists(arena, probe(false)), "absent stays unknown");
    assert!(arenas.exists(arena, probe(true)));
    for _ in 0..8 {
        assert!(arenas.exists(arena, probe(false)), "remembered");
    }
    assert_eq!(probes.get(), 2, "only the first sighting probed");
    arenas.forget(arena);
    assert!(
        !arenas.exists(arena, probe(false)),
        "a removal probes again"
    );
    let segment = RecordArtifactFile::Segment {
        segment: 1,
        generation: 1,
    };
    assert!(arenas.exists(segment, probe(true)));
    assert!(
        !arenas.exists(segment, probe(false)),
        "only arenas are remembered"
    );
    assert_eq!(probes.get(), 5);
}
