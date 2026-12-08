//! A fresh lease verifies the published release head and preserves the
//! checkpoint produced by the first recovery.

use {
    crate::blob_crash::recovery::recover_closed_store,
    crate::blob_reclaim_released_crash::retirement_witness::selected_root,
    crate::physical_blob_journeys::blob_crash::kill_at,
    crate::physical_blob_journeys::blob_reclaim_released_crash::ROLE,
    worth_store::physical_runtime::{RecoveryCheckpointReason, RecoveryFailureKind},
    worth_store_physical_format::RecordArtifactFile,
};

#[test]
fn second_fresh_recovery_preserves_the_first_published_v3_drop() {
    let world = kill_at(ROLE, std::time::Duration::from_secs(240));
    let (source, format) =
        crate::blob_reclaim_released_crash::retirement_witness::selected_root(&world.root);
    let (publication, _) =
        crate::blob_reclaim_released_crash::retirement_witness::selected_publication_extent(
            &world.root,
            &source,
        );
    recover_closed_store(&world.root);
    let (first, first_format) =
        crate::blob_reclaim_released_crash::retirement_witness::selected_root(&world.root);
    assert_eq!(first_format, format);
    let first_placements =
        crate::blob_reclaim_released_crash::retirement_witness::selected_placements(
            &world.root,
            &first,
        );
    assert_eq!(first.generation(), source.generation() + 1);
    assert!(first_placements
        .iter()
        .all(|placement| placement.record() != publication));
    let checkpoint = std::fs::read(world.root.join("families/checkpoint.current")).unwrap();
    let reopened = crate::blob_crash::recovery::open_for_recovery(&world.root)
        .unwrap_or_else(|failure| panic!("repeat recovery refused: {failure:?}"));
    assert_eq!(reopened.report.replayed_wal_frames, 0);
    assert!(reopened.report.blob_catalog_verified);
    drop(reopened);
    let (second, second_format) =
        crate::blob_reclaim_released_crash::retirement_witness::selected_root(&world.root);
    assert_eq!(second_format, format);
    assert_eq!(
        second, first,
        "repeat recovery must not resurrect a dropped WAL target"
    );
    assert_eq!(
        crate::blob_reclaim_released_crash::retirement_witness::selected_placements(
            &world.root,
            &second
        ),
        first_placements
    );
    assert_eq!(
        std::fs::read(world.root.join("families/checkpoint.current")).unwrap(),
        checkpoint
    );
}

#[test]
fn damaged_release_head_after_first_recovery_denies_repeat() {
    let world = kill_at(ROLE, std::time::Duration::from_secs(240));
    recover_closed_store(&world.root);
    let (root, _) = selected_root(&world.root);
    let head = root
        .release_custody_head_root()
        .expect("selected release head");
    let artifact = RecordArtifactFile::ReleaseCustodyHeadBlock {
        generation: head.generation(),
        block: head.block(),
    };
    let path = world
        .root
        .join("families/records/roots")
        .join(artifact.file_name());
    let mut bytes = std::fs::read(&path).expect("read selected release head");
    bytes[0] ^= 0x80;
    std::fs::write(path, bytes).expect("damage selected release head");
    let Err(failure) = crate::blob_crash::recovery::open_for_recovery(&world.root) else {
        panic!("damaged release head must deny repeat recovery");
    };
    assert!(
        matches!(
            failure.kind,
            RecoveryFailureKind::CorruptCheckpointOrManifest {
                generation,
                reason: RecoveryCheckpointReason::RecoveredHeadReadRejected,
            } if generation == root.generation()
        ),
        "{failure:?}"
    );
}
