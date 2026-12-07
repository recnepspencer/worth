use super::*;
use crate::tests::{lifecycle, native_schema};
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_store::physical_runtime::{
    AdmittedPhysicalDurabilityPolicy, MediaOwnedPhysicalRuntime, OwnershipReleaseOutcome,
    PhysicalDurabilityStateReopenFailure, PhysicalWalOpenFailure,
    PhysicalWorkRuntimeConstructionFailure, RecordBootstrapFailure, RecordServingRebindReason,
    RecordServingStaleReason,
};
use worth_store_physical_format::{BootstrapCatalog, RecordArtifactFile};

#[test]
fn serving_open_preserves_a_stale_free_space_generation() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let request = execution_request();
    let execution = ExecutionRequest::serial(&request);
    let home = lifecycle::open(root, &execution);
    let original = std::fs::read(free_space_path(root, catalog_generation(root))).unwrap();
    native_schema::commit(home.relational().runtime(), &execution, "new-generation");
    assert!(matches!(
        home.close(&execution),
        crate::ApplicationHomeCloseOutcome::Closed { .. }
    ));
    let selected = free_space_path(root, catalog_generation(root));
    assert_ne!(std::fs::read(&selected).unwrap(), original);
    std::fs::write(selected, original).unwrap();

    let media = media(root);
    let policy = policy(&media);
    assert_refusal(
        media,
        policy,
        Cause::Stale(RecordServingStaleReason::FreeSpaceGenerationMismatch),
    );
}

#[test]
fn serving_open_preserves_the_durability_rebind_reason() {
    let source = tempfile::tempdir().unwrap();
    let target = tempfile::tempdir().unwrap();
    let source_media = media(source.path());
    let foreign_policy = policy(&source_media);
    source_media.close();

    assert_refusal(
        media(target.path()),
        foreign_policy,
        Cause::RebindRequired(RecordServingRebindReason::PhysicalDurabilityStoreMismatch),
    );
}

#[test]
fn serving_open_preserves_rejection_of_a_tampered_wal_member() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let request = execution_request();
    let execution = ExecutionRequest::serial(&request);
    let home = lifecycle::open(root, &execution);
    native_schema::commit(home.relational().runtime(), &execution, "durable-member");
    assert!(matches!(
        home.close(&execution),
        crate::ApplicationHomeCloseOutcome::Closed { .. }
    ));
    let wal = root.join("families/wal/segment-1-generation-1.wal");
    let tampered = reseal_outer_wal_frame_with_damaged_redo(&wal);

    let media = media(root);
    let policy = policy(&media);
    assert_refusal(
        media,
        policy,
        Cause::Failed(RecordBootstrapFailure::WorkRuntimeConstruction(
            PhysicalWorkRuntimeConstructionFailure::DurabilityStateReopenRejected(
                PhysicalDurabilityStateReopenFailure::Wal(
                    PhysicalWalOpenFailure::MemberPayloadRejected,
                ),
            ),
        )),
    );
    assert_eq!(std::fs::read(wal).unwrap(), tampered);
}

fn assert_refusal(
    media: MediaOwnedPhysicalRuntime,
    policy: AdmittedPhysicalDurabilityPolicy,
    expected: Cause,
) {
    let open = PhysicalRecordOpen::new(profile::record_format(), profile::access(), policy)
        .with_residency_policy(profile::residency())
        .with_journal_registry(crate::registry::registry());
    let refusal = finish_record_open(media.open_record_store(open))
        .err()
        .expect("Store must refuse this serving open");
    assert_eq!(refusal.stage(), Stage::ServingOpen);
    let source = std::error::Error::source(&refusal)
        .and_then(|cause| cause.downcast_ref::<ApplicationHomeServingOpenRefusal>())
        .expect("the Store reason must be in the source chain");
    assert_eq!(source.cause(), &expected, "{}", refusal.detail());
    assert_eq!(source.release(), OwnershipReleaseOutcome::Released);
}

fn media(root: &Path) -> MediaOwnedPhysicalRuntime {
    super::super::media_admission::admit_fresh(
        root,
        FilesystemMediaAdmission::production(
            worth_store::physical_runtime::FilesystemAccessPosture::CoordinatedServiceAccount,
        ),
    )
    .unwrap()
}

fn policy(media: &MediaOwnedPhysicalRuntime) -> AdmittedPhysicalDurabilityPolicy {
    admit_durability(
        media.physical_durability_admission_basis(),
        Default::default(),
    )
    .unwrap()
}

fn execution_request() -> SerialRequest {
    SerialRequest::from_memory(
        SerialMemoryBudget::new(None),
        CancellationSource::new().token(),
        None,
    )
}

fn catalog_generation(root: &Path) -> u64 {
    let bytes = std::fs::read(root.join("families/records/bootstrap.catalog")).unwrap();
    BootstrapCatalog::decode(&bytes)
        .unwrap()
        .current_root()
        .generation()
        .get()
}

fn free_space_path(root: &Path, generation: u64) -> std::path::PathBuf {
    root.join("families/records/free-space")
        .join(RecordArtifactFile::FreeSpaceManifest { generation }.file_name())
}

fn reseal_outer_wal_frame_with_damaged_redo(path: &Path) -> Vec<u8> {
    // WAL frame V1 stores the payload length at byte 44, its CRC32C seal at
    // byte 84 and starts its payload at byte 88. Renew the outer seal while
    // leaving the member's authenticated binding to its original redo bytes.
    let mut bytes = std::fs::read(path).unwrap();
    let payload_start = 88;
    let payload_end =
        payload_start + u64::from_le_bytes(bytes[44..52].try_into().unwrap()) as usize;
    let redo_domain = b"store.physical.wal.canonical-redo.v3";
    let redo = bytes[payload_start..payload_end]
        .windows(redo_domain.len())
        .position(|window| window == redo_domain)
        .expect("the first frame contains the canonical redo payload");
    bytes[payload_start + redo] ^= 1;
    let seal = reference_crc32c(&[&bytes[..84], &bytes[payload_start..payload_end]]);
    bytes[84..payload_start].copy_from_slice(&seal.to_le_bytes());
    std::fs::write(path, &bytes).unwrap();
    bytes
}

/// Bit-at-a-time CRC32C, independent of the frame writer.
fn reference_crc32c(parts: &[&[u8]]) -> u32 {
    let mut crc = u32::MAX;
    for byte in parts.iter().flat_map(|part| part.iter()) {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0x82f6_3b78 & 0_u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}
