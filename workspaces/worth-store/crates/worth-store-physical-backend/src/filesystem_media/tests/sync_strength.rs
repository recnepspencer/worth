use super::super::operation_counters::MediaCounterCells;
use super::super::os_synchronization::{synchronize_data, synchronize_state};
use super::super::*;
use crate::{BackendCapabilityKind, BackendCapabilitySupportPosture, CapabilityEvidenceClass};
use std::io::Write;
use worth_proof::TransitionOutcome;

#[test]
fn full_and_barrier_flushes_complete_on_written_std_and_capability_files() {
    let parent = tempfile::tempdir().unwrap();
    let path = parent.path().join("flushed");
    let mut file = std::fs::File::create(&path).unwrap();
    file.write_all(b"frame").unwrap();
    for strength in [SyncStrength::Full, SyncStrength::Barrier] {
        synchronize_data(&file, strength).unwrap();
        synchronize_state(&file, strength).unwrap();
    }
    let directory =
        cap_std::fs::Dir::open_ambient_dir(parent.path(), cap_std::ambient_authority()).unwrap();
    let mut capability_file = directory
        .open_with("flushed", cap_std::fs::OpenOptions::new().write(true))
        .unwrap();
    capability_file.write_all(b"frame").unwrap();
    for strength in [SyncStrength::Full, SyncStrength::Barrier] {
        synchronize_data(&capability_file, strength).unwrap();
        synchronize_state(&capability_file, strength).unwrap();
    }
    assert_eq!(std::fs::read(&path).unwrap(), b"frame");
}

#[test]
fn file_sync_counters_partition_completed_flushes_by_strength() {
    let cells = MediaCounterCells::default();
    cells.file_sync(SyncStrength::Full);
    cells.file_sync(SyncStrength::Barrier);
    cells.file_sync(SyncStrength::Barrier);
    let snapshot = cells.snapshot();
    assert_eq!(
        (
            snapshot.file_syncs(),
            snapshot.full_syncs(),
            snapshot.barrier_syncs()
        ),
        (3, 1, 2)
    );
    assert_eq!(snapshot.directory_syncs(), 0);
}

#[test]
fn production_qualification_claims_barrier_fsync_only_where_it_is_weaker_than_full() {
    let parent = tempfile::tempdir().unwrap();
    let request = FilesystemQualificationRequest::production(
        &parent.path().join("store"),
        FilesystemAccessPosture::CoordinatedServiceAccount,
    );
    let TransitionOutcome::Success(media) = FilesystemMediaOwner::qualify(request).into_raw()
    else {
        panic!("production root qualification succeeds on a local temporary directory");
    };
    let capability = media.execution_capability();
    let barrier = capability
        .require(
            BackendCapabilityKind::BarrierFsync,
            CapabilityEvidenceClass::EstablishedByFilesystemAdmission,
        )
        .map(|claim| claim.kind());
    let expects_barrier = cfg!(target_vendor = "apple")
        && media
            .profile()
            .filesystem_type()
            .eq_ignore_ascii_case("apfs");
    if expects_barrier {
        assert_eq!(
            capability
                .support()
                .posture(BackendCapabilityKind::BarrierFsync),
            BackendCapabilitySupportPosture::Supported
        );
        assert_eq!(barrier.ok(), Some(BackendCapabilityKind::BarrierFsync));
    } else {
        assert_eq!(
            capability
                .support()
                .posture(BackendCapabilityKind::BarrierFsync),
            BackendCapabilitySupportPosture::Unsupported
        );
        assert!(
            barrier.is_err(),
            "barrier fsync is not a distinct claim here"
        );
    }
    media.close();
}

#[test]
fn barrier_fsync_posture_requires_apple_apfs_mount() {
    use super::super::capability_qualification::barrier_fsync_posture;
    assert_eq!(
        barrier_fsync_posture(true, "apfs", BackendCapabilitySupportPosture::Supported),
        BackendCapabilitySupportPosture::Supported
    );
    assert_eq!(
        barrier_fsync_posture(true, "APFS", BackendCapabilitySupportPosture::Supported),
        BackendCapabilitySupportPosture::Supported
    );
    assert_eq!(
        barrier_fsync_posture(true, "hfs", BackendCapabilitySupportPosture::Supported),
        BackendCapabilitySupportPosture::Unsupported
    );
    assert_eq!(
        barrier_fsync_posture(true, "exfat", BackendCapabilitySupportPosture::Supported),
        BackendCapabilitySupportPosture::Unsupported
    );
    assert_eq!(
        barrier_fsync_posture(false, "apfs", BackendCapabilitySupportPosture::Supported),
        BackendCapabilitySupportPosture::Unsupported
    );
}
