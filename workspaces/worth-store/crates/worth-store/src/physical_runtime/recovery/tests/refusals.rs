use std::fs;

use worth_store_physical_format::physical_work_obligation::{
    encode_physical_work_obligation_v6, PhysicalWorkArtifactCode,
    PhysicalWorkObligationOperationCode, PhysicalWorkObligationTargetCode,
    PhysicalWorkObligationV6,
};

use crate::physical_runtime::{
    executor::RefusalDisposition, PhysicalDurabilityStateReopenFailure,
    PhysicalIdempotencyReopenFailure, PhysicalWalOpenFailure, PhysicalWorkOperationFamily,
    PhysicalWorkProfileDenial, PhysicalWorkRecoveryTarget, PhysicalWorkRuntimeConstructionFailure,
    RecordBootstrapDenial, RecordBootstrapFailure, RecordServingRebindReason,
    RecoveryCheckpointReason, RecoveryFailureKind, RecoveryFailureReport, RecoveryPolicyDenial,
    RecoveryWorkReason,
};

use super::{fixture::artifact_snapshot, Home, PhysicalOpenMode};
use crate::physical_runtime::recovery::{refusal, replay_wal::WalReplay};

fn refuse_without_writes(home: &Home) -> RecoveryFailureReport {
    let (media, request) = home.admit();
    let before = artifact_snapshot(home.path());
    let failure = media
        .open_or_recover(request, PhysicalOpenMode::OpenExisting)
        .unwrap_err();
    assert_eq!(artifact_snapshot(home.path()), before);
    failure
}

#[test]
fn retired_store_and_wal_envelopes_are_refused_without_writes() {
    for artifact in [
        "root-current.selector",
        "bootstrap.catalog",
        "roots/root-0000000000000002.manifest",
        "free-space/free-space-0000000000000002.manifest",
        "wal",
    ] {
        let home = Home::new();
        let writer = home.open(PhysicalOpenMode::CreateNew).unwrap().runtime;
        home.record_batch(&writer, 1, 1);
        assert!(writer.publish_committed_backlog().unwrap());
        drop(writer);
        let file = if artifact == "wal" {
            home.wal().pop().unwrap().1
        } else {
            home.path().join("families/records").join(artifact)
        };
        let mut bytes = fs::read(&file).unwrap();
        bytes[..8].copy_from_slice(if artifact == "wal" {
            b"WORTHWAL"
        } else {
            b"WRC5FRM\0"
        });
        if artifact == "wal" {
            bytes[8..10].copy_from_slice(&5_u16.to_le_bytes());
        } else {
            bytes[9] = 5;
        }
        fs::write(file, bytes).unwrap();
        fs::write(
            home.path().join("staging/records/keep.pending"),
            b"do not mutate",
        )
        .unwrap();

        let failure = refuse_without_writes(&home);
        assert_eq!(
            failure.kind,
            RecoveryFailureKind::UnsupportedFormatVersion {
                found: 5,
                supported: 1
            },
            "{artifact}"
        );
        assert_eq!(
            failure.disposition,
            RefusalDisposition::PolicyOrBudgetDenied
        );
    }
}

#[test]
fn unresolved_work_refuses_before_recovery_changes_any_artifact() {
    for (family, target) in [
        (
            PhysicalWorkObligationOperationCode::RootPublication,
            PhysicalWorkObligationTargetCode::ArtifactRemoval(PhysicalWorkArtifactCode::Segment {
                segment: 2,
                generation: 1,
            }),
        ),
        (
            PhysicalWorkObligationOperationCode::WalReclamation,
            PhysicalWorkObligationTargetCode::WalSegmentReclamation {
                segment: 2,
                generation: 1,
            },
        ),
    ] {
        for (damaged, pending_wal) in [(false, false), (false, true), (true, false), (true, true)] {
            let home = Home::new();
            let writer = home.open(PhysicalOpenMode::CreateNew).unwrap().runtime;
            let runtime = writer.runtime_identity().get();
            let incarnation = writer
                .observer()
                .acquisition_snapshot()
                .unwrap()
                .lifecycle_generation()
                .get();
            let operation = 71;
            let obligation = PhysicalWorkObligationV6::new(
                writer.store_identity().bytes(),
                runtime,
                incarnation,
                operation,
                family,
                target,
                None,
            )
            .unwrap();
            if pending_wal {
                home.record_batch(&writer, 1, 1);
            }
            drop(writer);
            if pending_wal {
                let (_, wal) = home.wal().pop().unwrap();
                let intact = fs::read(&wal).unwrap();
                let mut torn = intact.clone();
                torn.extend_from_slice(&intact[..11]);
                fs::write(wal, torn).unwrap();
                fs::write(
                    home.path().join("staging/records/keep.pending"),
                    b"unpublished",
                )
                .unwrap();
            }
            let journal = home.path().join("families/physical-work");
            fs::create_dir_all(&journal).unwrap();
            let marker = journal.join(format!(
                "effect-{runtime:016x}-{incarnation:016x}-{operation:016x}.pending"
            ));
            let encoded = encode_physical_work_obligation_v6(obligation);
            fs::write(marker, if damaged { &encoded[..11] } else { &encoded }).unwrap();
            let failure = refuse_without_writes(&home);
            assert_eq!(
                failure.disposition,
                RefusalDisposition::MediaOrIntegrityFault
            );
            let RecoveryFailureKind::CorruptCheckpointOrManifest {
                reason: RecoveryCheckpointReason::Work(reason),
                ..
            } = failure.kind
            else {
                panic!("expected an unresolved work refusal, got {failure:?}");
            };
            if damaged {
                assert_eq!(reason, RecoveryWorkReason::DamagedJournal);
            } else {
                match family {
                    PhysicalWorkObligationOperationCode::RootPublication => assert!(matches!(
                        reason,
                        RecoveryWorkReason::UnresolvedObligation {
                            family: PhysicalWorkOperationFamily::RootPublication,
                            target: PhysicalWorkRecoveryTarget::ArtifactRemoval(_),
                        }
                    )),
                    PhysicalWorkObligationOperationCode::WalReclamation => assert!(matches!(
                        reason,
                        RecoveryWorkReason::UnresolvedObligation {
                            family: PhysicalWorkOperationFamily::WalReclamation,
                            target: PhysicalWorkRecoveryTarget::WalSegmentReclamation { .. },
                        }
                    )),
                    _ => unreachable!("fixture enumerates two work families"),
                }
            }
        }
    }
}

#[test]
fn truncated_origin_segment_cannot_rewind_a_published_root() {
    let home = Home::new();
    let writer = home.open(PhysicalOpenMode::CreateNew).unwrap().runtime;
    home.record_batch(&writer, 1, 1);
    assert!(writer.publish_committed_backlog().unwrap());
    drop(writer);
    let (identity, wal) = home.wal().pop().unwrap();
    assert_eq!(
        identity,
        worth_store_physical_format::wal::WAL_ORIGIN.artifact()
    );
    let bytes = fs::read(&wal).unwrap();
    for length in [14, 0] {
        fs::write(&wal, &bytes[..length]).unwrap();
        fs::write(
            home.path().join("staging/records/keep.pending"),
            b"unpublished",
        )
        .unwrap();

        let failure = refuse_without_writes(&home);
        assert_eq!(failure.partial_report.base_generation, 2);
        assert_eq!(
            failure.disposition,
            RefusalDisposition::MediaOrIntegrityFault
        );
        assert!(matches!(
            failure.kind,
            RecoveryFailureKind::CorruptWalTail { .. }
        ));
    }
    fs::remove_file(&wal).unwrap();
    fs::remove_dir(wal.parent().unwrap()).unwrap();
    let failure = refuse_without_writes(&home);
    assert_eq!(failure.partial_report.base_generation, 2);
    assert!(matches!(
        failure.kind,
        RecoveryFailureKind::CorruptWalTail { .. }
    ));
}

#[test]
fn policy_and_limit_denials_keep_their_disposition_and_typed_evidence() {
    let configuration = refusal::bootstrap(RecordBootstrapDenial::ConfigurationMismatch, 0);
    assert_eq!(
        configuration,
        RecoveryFailureKind::PolicyDenied(RecoveryPolicyDenial::ConfigurationMismatch)
    );
    let durability =
        refusal::rebind(RecordServingRebindReason::PhysicalDurabilityAdmissionBasisMismatch);
    let profile = refusal::construction(
        RecordBootstrapFailure::WorkRuntimeConstruction(
            PhysicalWorkRuntimeConstructionFailure::ProfileRejected(
                PhysicalWorkProfileDenial::WorkFamilySetEmpty,
            ),
        ),
        0,
        &WalReplay::default(),
    );
    for denial in [configuration, durability, profile] {
        assert_eq!(
            denial.disposition(),
            RefusalDisposition::PolicyOrBudgetDenied
        );
    }

    let mut wal = WalReplay::default();
    wal.inventory_limit = 3;
    let limits = [
        (
            "WAL segment inventory",
            wal.failure(PhysicalWalOpenFailure::InventoryLimitExceeded),
        ),
        (
            "live idempotency bindings",
            binding_limit(PhysicalIdempotencyReopenFailure::LiveBindingLimitExceeded {
                observed: 4,
                cap: 3,
            }),
        ),
        (
            "pending unresolved mutations",
            binding_limit(
                PhysicalIdempotencyReopenFailure::PendingUnresolvedLimitExceeded {
                    observed: 4,
                    cap: 3,
                },
            ),
        ),
    ];
    for (limit, denial) in limits {
        assert_eq!(
            denial,
            RecoveryFailureKind::ResourceLimitExceeded {
                limit,
                observed: 4,
                cap: 3
            }
        );
        assert_eq!(
            denial.disposition(),
            RefusalDisposition::PolicyOrBudgetDenied
        );
    }
    let projection = wal.failure(PhysicalWalOpenFailure::UnsupportedRecoveryProjectionVersion(5));
    assert_eq!(
        projection,
        RecoveryFailureKind::UnsupportedFormatVersion {
            found: 5,
            supported: 1
        }
    );
    assert_eq!(
        projection.disposition(),
        RefusalDisposition::PolicyOrBudgetDenied
    );
}

fn binding_limit(failure: PhysicalIdempotencyReopenFailure) -> RecoveryFailureKind {
    refusal::construction(
        RecordBootstrapFailure::WorkRuntimeConstruction(
            PhysicalWorkRuntimeConstructionFailure::DurabilityStateReopenRejected(
                PhysicalDurabilityStateReopenFailure::Idempotency(failure),
            ),
        ),
        0,
        &WalReplay::default(),
    )
}
