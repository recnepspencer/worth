use std::{fs, path::Path};

use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_store::physical_runtime::PhysicalWalOpenFailure;
use worth_store_physical_format::STORE_FORMAT_VERSION;

use crate::tests::{lifecycle, native_schema, program};
use crate::{
    recover_home, ApplicationHomeCloseOutcome, ApplicationHomePhysicalRefusalKind,
    RecoveryFailureKind, RecoveryFailureReport, RecoveryOutcomeKind, RecoverySelectorReason,
    RecoveryWalReason, RefusalDisposition,
};

fn serial_request() -> SerialRequest {
    SerialRequest::from_memory(
        SerialMemoryBudget::new(None),
        CancellationSource::new().token(),
        None,
    )
}

#[test]
fn fresh_directory_reports_creation_and_clean_close_reopens_without_replay() {
    let directory = tempfile::tempdir().unwrap();
    let request = serial_request();
    let execution = ExecutionRequest::serial(&request);
    let home = lifecycle::open(directory.path(), &execution);
    let fresh = home.recovery_report().unwrap();
    assert_eq!(fresh.outcome, RecoveryOutcomeKind::CreatedFresh);
    assert_eq!(fresh.replayed_wal_frames, 0);
    let store_identity = fresh.store_identity;

    native_schema::commit(
        home.relational().runtime(),
        &execution,
        "before-clean-close",
    );
    assert!(matches!(
        home.close(&execution),
        ApplicationHomeCloseOutcome::Closed { .. }
    ));

    let home = lifecycle::open(directory.path(), &execution);
    let clean = home.recovery_report().unwrap();
    assert_eq!(clean.store_identity, store_identity);
    assert_eq!(clean.outcome, RecoveryOutcomeKind::CleanOpen);
    assert_eq!(clean.replayed_wal_frames, 0);
}

#[test]
fn wal_only_directory_reopen_recovers_commits_on_a_two_mib_thread() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let request = serial_request();
    let execution = ExecutionRequest::serial(&request);
    let home = lifecycle::open(root, &execution);
    let home_identity = home.home_identity();
    let catalog = root.join("families/records/bootstrap.catalog");
    let initial_catalog = fs::read(&catalog).unwrap();
    for key in ["first-wal-record", "second-wal-record"] {
        native_schema::commit(home.relational().runtime(), &execution, key);
    }
    let committed = native_schema::artifacts(&execution, home.relational().runtime());
    assert_eq!(committed.len(), 2);
    drop(home);
    assert_eq!(
        fs::read(&catalog).unwrap(),
        initial_catalog,
        "the writer left the committed tail in the WAL"
    );

    let root = root.to_owned();
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || {
            let request = serial_request();
            let execution = ExecutionRequest::serial(&request);
            let home = lifecycle::open(&root, &execution);
            let recovered = home.recovery_report().unwrap();
            assert_eq!(recovered.outcome, RecoveryOutcomeKind::ReplayedWalTail);
            assert!(recovered.replayed_wal_frames > 0);
            assert_eq!(home.home_identity(), home_identity);
            assert_eq!(
                native_schema::artifacts(&execution, home.relational().runtime()),
                committed
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn existing_namespace_identity_without_record_family_refuses_reinitialization() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("home");
    let request = serial_request();
    let execution = ExecutionRequest::serial(&request);
    let home = lifecycle::open(&root, &execution);
    assert!(matches!(
        home.close(&execution),
        ApplicationHomeCloseOutcome::Closed { .. }
    ));

    let identity = root.join("namespace/identity");
    let before = fs::read(&identity).unwrap();
    for name in ["families", "staging"] {
        fs::rename(root.join(name), directory.path().join(name)).unwrap();
        fs::create_dir(root.join(name)).unwrap();
    }

    let refusal = recover_home(program::request(&root), &execution)
        .err()
        .expect("an existing namespace identity must prevent fresh initialization");
    let report = failure_report(&refusal);
    assert_eq!(
        report.kind,
        RecoveryFailureKind::CorruptRootSelector {
            reason: RecoverySelectorReason::IncompleteRecordFamily,
        }
    );
    assert_eq!(
        report.disposition,
        RefusalDisposition::MediaOrIntegrityFault
    );
    assert_eq!(fs::read(&identity).unwrap(), before);
    assert!(!root.join("families/records").exists());
}

#[test]
fn retired_and_damaged_catalogs_report_distinct_typed_refusals() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let request = serial_request();
    let execution = ExecutionRequest::serial(&request);
    let home = lifecycle::open(root, &execution);
    assert!(matches!(
        home.close(&execution),
        ApplicationHomeCloseOutcome::Closed { .. }
    ));

    let catalog = root.join("families/records/bootstrap.catalog");
    let original = fs::read(&catalog).unwrap();
    let mut retired = original.clone();
    retired[..8].copy_from_slice(b"WRC5FRM\0");
    retired[9] = 5;
    fs::write(&catalog, &retired).unwrap();
    let refusal = recover_home(program::request(root), &execution)
        .err()
        .expect("a retired Store format must refuse");
    assert!(matches!(
        &refusal,
        super::ApplicationHomeOpenRefusal::Physical(cause)
            if cause.kind() == ApplicationHomePhysicalRefusalKind::UnsupportedRootSchema { observed: 5 }
    ));
    assert_eq!(
        failure_report(&refusal).kind,
        RecoveryFailureKind::UnsupportedFormatVersion {
            found: 5,
            supported: STORE_FORMAT_VERSION,
        }
    );
    assert_eq!(
        failure_report(&refusal).disposition,
        RefusalDisposition::PolicyOrBudgetDenied
    );
    assert_eq!(fs::read(&catalog).unwrap(), retired);

    let damaged = &original[..11];
    fs::write(&catalog, damaged).unwrap();
    let refusal = recover_home(program::request(root), &execution)
        .err()
        .expect("a damaged Store catalog must refuse");
    assert_eq!(
        failure_report(&refusal).kind,
        RecoveryFailureKind::CorruptRootSelector {
            reason: RecoverySelectorReason::CatalogDamaged,
        }
    );
    assert_eq!(
        failure_report(&refusal).disposition,
        RefusalDisposition::MediaOrIntegrityFault
    );
    assert_eq!(fs::read(&catalog).unwrap(), damaged);
    assert_reopens(root, &execution, &catalog, &original);
}

#[test]
fn resealed_wal_with_a_damaged_member_returns_the_typed_integrity_fault() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let request = serial_request();
    let execution = ExecutionRequest::serial(&request);
    let home = lifecycle::open(root, &execution);
    native_schema::commit(home.relational().runtime(), &execution, "durable-member");
    assert!(matches!(
        home.close(&execution),
        ApplicationHomeCloseOutcome::Closed { .. }
    ));
    let wal = root.join("families/wal/segment-1-generation-1.wal");
    let tampered = reseal_outer_wal_frame_with_damaged_redo(&wal);

    let refusal = recover_home(program::request(root), &execution)
        .err()
        .expect("a damaged WAL member must refuse");
    let report = failure_report(&refusal);
    assert!(matches!(
        report.kind,
        RecoveryFailureKind::CorruptWalTail {
            reason: RecoveryWalReason::Inventory(PhysicalWalOpenFailure::MemberPayloadRejected),
            ..
        }
    ));
    assert_eq!(
        report.disposition,
        RefusalDisposition::MediaOrIntegrityFault
    );
    assert_eq!(fs::read(wal).unwrap(), tampered);
}

fn failure_report(refusal: &super::ApplicationHomeOpenRefusal) -> &RecoveryFailureReport {
    let source = std::error::Error::source(refusal)
        .and_then(std::error::Error::source)
        .and_then(|cause| cause.downcast_ref::<RecoveryFailureReport>());
    let super::ApplicationHomeOpenRefusal::Physical(refusal) = refusal else {
        panic!("expected a physical refusal, got {refusal:?}");
    };
    let report = refusal.recovery_failure().expect("typed physical refusal");
    assert_eq!(refusal.recovery_effects(), Some(0));
    assert_eq!(source, Some(report));
    report
}

fn assert_reopens(root: &Path, execution: &ExecutionRequest<'_, '_>, catalog: &Path, bytes: &[u8]) {
    fs::write(catalog, bytes).unwrap();
    let home = lifecycle::open(root, execution);
    assert_eq!(
        home.recovery_report().unwrap().outcome,
        RecoveryOutcomeKind::CleanOpen
    );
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
