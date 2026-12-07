//! Law 21: a root manifest in a retired pre-consolidation envelope is
//! refused at resident admission with a typed unsupported-store-format
//! rejection, and admission writes no byte of it.
use sha2::{Digest, Sha256};
use worth_store_physical_format::integrity::{
    validate_root_manifest, PhysicalIntegrityRejection, PhysicalIntegrityVersionAxis,
    RootManifestIntegrityValidation, UntrustedPhysicalArtifact,
};
use worth_store_physical_format::STORE_FORMAT_VERSION;

use super::super::load::ResidentAdmissionContext;
use super::super::root_manifest::project_loaded_root_manifest;
use super::support::*;
use crate::physical_runtime::ResidentAdmissionCounterCells;

/// The current root manifest re-enveloped as a retired frame: the
/// pre-consolidation magic and one of its retired root schemas.
fn retired_manifest(schema: u8) -> Vec<u8> {
    let mut bytes = manifest_bytes(7, format());
    bytes[..8].copy_from_slice(b"WRC5FRM\0");
    bytes[9] = schema;
    bytes
}

#[test]
fn a_retired_root_manifest_is_refused_typed_and_left_byte_identical() {
    let store = store(79);
    let format = format();
    for schema in [2, 3, 4, 5, 6, 7, 9, 10] {
        let bytes = retired_manifest(schema);
        let digest: [u8; 32] = Sha256::digest(&bytes).into();

        let validation = validate_root_manifest(
            UntrustedPhysicalArtifact::from_bounded_bytes(&bytes),
            scope(store, format, 7, bytes.len()),
        )
        .0;
        let RootManifestIntegrityValidation::Rejected(PhysicalIntegrityRejection::Unsupported(
            posture,
        )) = validation
        else {
            panic!("schema {schema}: a retired envelope is an unsupported store format");
        };
        assert_eq!(posture.axis(), PhysicalIntegrityVersionAxis::StoreFormat);
        assert_eq!(posture.observed(), u32::from(schema));

        let (_pool, _allocation, lease) = loaded_manifest(store, 7, &bytes);
        let counters = ResidentAdmissionCounterCells::default();
        let lifecycle = lifecycle();
        assert!(
            project_loaded_root_manifest(
                &lease,
                store,
                format,
                7,
                ResidentAdmissionContext::new(lifecycle.observation_state(), &counters),
            )
            .is_err(),
            "schema {schema}: resident admission refuses the retired root"
        );
        let context = ResidentAdmissionContext::new(lifecycle.observation_state(), &counters);
        let resident = context
            .exact_input(&lease, scope(store, format, 7, bytes.len()))
            .expect("the refused frame stays resident");
        assert_eq!(
            <[u8; 32]>::from(Sha256::digest(resident.bytes())),
            digest,
            "refusal mutates no resident byte"
        );
    }
    assert_eq!(STORE_FORMAT_VERSION, 1);
}

fn crc32c_parts(parts: &[&[u8]]) -> u32 {
    let mut crc = !0_u32;
    for part in parts {
        for byte in *part {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0x82f6_3b78 & 0_u32.wrapping_sub(crc & 1));
            }
        }
    }
    !crc
}

fn reseal_frame(bytes: &mut [u8]) {
    let crc = crc32c_parts(&[&bytes[..44], &bytes[48..]]);
    bytes[44..48].copy_from_slice(&crc.to_le_bytes());
}

fn snapshot_records_tree(
    root: &std::path::Path,
) -> std::collections::BTreeMap<std::path::PathBuf, [u8; 32]> {
    fn walk(
        base: &std::path::Path,
        dir: &std::path::Path,
        out: &mut std::collections::BTreeMap<std::path::PathBuf, [u8; 32]>,
    ) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(base, &path, out);
            } else {
                let rel = path.strip_prefix(base).unwrap().to_path_buf();
                out.insert(rel, Sha256::digest(std::fs::read(&path).unwrap()).into());
            }
        }
    }
    let records = root.join("families/records");
    let mut out = std::collections::BTreeMap::new();
    walk(&records, &records, &mut out);
    out
}

fn admit_test_media(root: &std::path::Path) -> crate::physical_runtime::MediaOwnedPhysicalRuntime {
    use crate::physical_runtime::{
        FilesystemMediaAdmission, PhysicalRuntimeAdmission, PhysicalStore,
    };
    use worth_execution::MonotonicClock;
    use worth_proof::TransitionOutcome;
    use worth_store_physical_backend::FilesystemAccessPosture;

    let runtime = PhysicalStore::admit(
        PhysicalRuntimeAdmission::new(MonotonicClock::system(), root).unwrap(),
    )
    .unwrap();
    let TransitionOutcome::Success(media) = runtime
        .try_admit_filesystem_media(FilesystemMediaAdmission::production(
            FilesystemAccessPosture::CoordinatedServiceAccount,
        ))
        .into_raw()
    else {
        panic!("filesystem media admission must succeed");
    };
    media
}

fn test_durability(
    media: &crate::physical_runtime::MediaOwnedPhysicalRuntime,
) -> crate::physical_runtime::AdmittedPhysicalDurabilityPolicy {
    use crate::physical_runtime::{
        CheckpointMemoryLimit, GroupCommitDelay, GroupCommitLimit, IdempotencyRetentionGenerations,
        LiveIdempotencyBindingLimit, PendingUnresolvedMutationLimit, PhysicalCheckpointPolicy,
        PhysicalDurabilityDeclaration, PhysicalIdempotencyPolicy, PhysicalWalPolicy,
        RetainedWalTailLimit, WalSegmentByteLimit, WalSegmentInventoryLimit,
    };
    use std::num::{NonZeroU32, NonZeroU64};
    use worth_proof::TransitionOutcome;

    let TransitionOutcome::Success(durability) = PhysicalDurabilityDeclaration::builder()
        .group_commit(
            GroupCommitLimit::new(NonZeroU32::new(8).unwrap()),
            GroupCommitDelay::new(NonZeroU64::new(1).unwrap()),
        )
        .wal(PhysicalWalPolicy::segmented(
            WalSegmentByteLimit::new(NonZeroU64::new(1 << 20).unwrap()),
            WalSegmentInventoryLimit::new(NonZeroU32::new(64).unwrap()),
        ))
        .idempotency(PhysicalIdempotencyPolicy::new(
            IdempotencyRetentionGenerations::new(NonZeroU64::new(4).unwrap()),
            PendingUnresolvedMutationLimit::new(NonZeroU32::new(64).unwrap()),
            LiveIdempotencyBindingLimit::new(NonZeroU32::new(256).unwrap()),
        ))
        .checkpoint(PhysicalCheckpointPolicy::fuzzy(
            CheckpointMemoryLimit::new(NonZeroU64::new(1 << 20).unwrap()),
            RetainedWalTailLimit::new(NonZeroU64::new(16 << 20).unwrap()),
        ))
        .admit(media.physical_durability_admission_basis().unwrap())
        .into_raw()
    else {
        panic!("qualified media admits durability");
    };
    durability
}

fn open_and_expect_denial(
    root: &std::path::Path,
) -> crate::physical_runtime::RecordBootstrapDenial {
    use crate::physical_runtime::{
        AdmittedPhysicalRecordFormat, PhysicalRecordAccessPolicy, PhysicalRecordFormatDeclaration,
        PhysicalRecordOpen,
    };
    use worth_proof::TransitionOutcome;

    let media = admit_test_media(root);
    let durability = test_durability(&media);
    let fmt = AdmittedPhysicalRecordFormat::admit(
        PhysicalRecordFormatDeclaration::builder().admit().unwrap(),
    );
    let access = PhysicalRecordAccessPolicy::builder().admit(fmt).unwrap();
    let request = PhysicalRecordOpen::new(fmt, access, durability);
    let TransitionOutcome::Denied(denial) = media.open_record_store(request).into_raw() else {
        panic!("retired or deleted on-disk format must be refused at PhysicalRecordOpen");
    };
    let reason = denial.reason();
    let _ = denial.into_runtime().close();
    reason
}

#[test]
fn opening_on_disk_retired_store_refuses_typed_and_mutates_no_file() {
    use crate::physical_runtime::{
        AdmittedPhysicalRecordFormat, ManifestEntryCapacity, PhysicalRecordAccessPolicy,
        PhysicalRecordFormatDeclaration, PhysicalRecordInitialization, PhysicalRecordOpen,
        PhysicalRecordPlacementPolicy, RecordBootstrapDenial,
    };
    use std::num::NonZeroU16;
    use worth_proof::TransitionOutcome;

    let dir = tempfile::tempdir().unwrap();
    let fmt = AdmittedPhysicalRecordFormat::admit(
        PhysicalRecordFormatDeclaration::builder().admit().unwrap(),
    );
    let placement = PhysicalRecordPlacementPolicy::builder()
        .manifest_capacity(ManifestEntryCapacity::new(NonZeroU16::new(64).unwrap().get()).unwrap())
        .admit(fmt)
        .unwrap();
    let access = PhysicalRecordAccessPolicy::builder().admit(fmt).unwrap();
    {
        let media = admit_test_media(dir.path());
        let durability = test_durability(&media);
        let init = PhysicalRecordInitialization::new(fmt, placement, access, durability);
        let TransitionOutcome::Success(serving) = media.initialize_record_store(init).into_raw()
        else {
            panic!("fresh store initialization must succeed");
        };
        let _ = serving.close();
    }

    let catalog_path = dir.path().join("families/records/bootstrap.catalog");
    let root_path = dir
        .path()
        .join("families/records/roots/root-0000000000000001.manifest");
    let original_catalog = std::fs::read(&catalog_path).unwrap();
    let original_root = std::fs::read(&root_path).unwrap();

    // 1. Retired WRC5FRM\0 magic on bootstrap.catalog.
    let mut legacy_catalog = original_catalog.clone();
    legacy_catalog[..8].copy_from_slice(b"WRC5FRM\0");
    reseal_frame(&mut legacy_catalog);
    std::fs::write(&catalog_path, &legacy_catalog).unwrap();
    let before = snapshot_records_tree(dir.path());
    let denial = open_and_expect_denial(dir.path());
    assert!(
        matches!(
            denial,
            RecordBootstrapDenial::CatalogDamaged
                | RecordBootstrapDenial::UnsupportedPhysicalRecordFormat(_)
        ),
        "unexpected catalog denial: {denial:?}"
    );
    assert_eq!(snapshot_records_tree(dir.path()), before);
    std::fs::write(&catalog_path, &original_catalog).unwrap();

    // 2. Retired WRC5FRM\0 magic across retired schemas 2..=10 and 12 on root manifest.
    for schema in [2_u8, 3, 4, 5, 6, 7, 8, 9, 10, 12] {
        let mut legacy_root = original_root.clone();
        legacy_root[..8].copy_from_slice(b"WRC5FRM\0");
        legacy_root[9] = schema;
        reseal_frame(&mut legacy_root);
        std::fs::write(&root_path, &legacy_root).unwrap();
        let before = snapshot_records_tree(dir.path());
        let denial = open_and_expect_denial(dir.path());
        assert_eq!(
            denial,
            RecordBootstrapDenial::CurrentRootDamaged,
            "legacy WRC5FRM\\0 schema {schema} must be refused"
        );
        assert_eq!(snapshot_records_tree(dir.path()), before);
    }

    // 3. Current WRST0001 magic with retired root schemas (3..=10, 12).
    for schema in [3_u8, 4, 5, 6, 7, 8, 9, 10, 12] {
        let mut retired_schema_root = original_root.clone();
        retired_schema_root[9] = schema;
        reseal_frame(&mut retired_schema_root);
        std::fs::write(&root_path, &retired_schema_root).unwrap();
        let before = snapshot_records_tree(dir.path());
        let denial = open_and_expect_denial(dir.path());
        assert_eq!(
            denial,
            RecordBootstrapDenial::CurrentRootDamaged,
            "WRST0001 retired schema {schema} must be refused"
        );
        assert_eq!(snapshot_records_tree(dir.path()), before);
    }

    // 4. Current WRST0001 magic with deleted DurableFrameKind::SegmentManifest (kind 5).
    let mut deleted_kind_root = original_root.clone();
    deleted_kind_root[8] = 5;
    reseal_frame(&mut deleted_kind_root);
    std::fs::write(&root_path, &deleted_kind_root).unwrap();
    let before = snapshot_records_tree(dir.path());
    let denial = open_and_expect_denial(dir.path());
    assert_eq!(denial, RecordBootstrapDenial::CurrentRootDamaged);
    assert_eq!(snapshot_records_tree(dir.path()), before);

    // 5. Restoring the original v1 root opens cleanly.
    std::fs::write(&root_path, &original_root).unwrap();
    let media = admit_test_media(dir.path());
    let durability = test_durability(&media);
    let open = PhysicalRecordOpen::new(fmt, access, durability);
    let TransitionOutcome::Success(serving) = media.open_record_store(open).into_raw() else {
        panic!("restored v1 store must reopen cleanly");
    };
    let _ = serving.close();
}
