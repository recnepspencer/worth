use super::*;
use crate::physical_runtime::durability::{
    IndeterminatePhysicalMutation, PhysicalMutationDurabilityRequest,
    PhysicalMutationFingerprintInput, PhysicalMutationIdempotencyKeyIdentity,
    PhysicalMutationIdentity, PhysicalMutationIndeterminateStage, PhysicalMutationOperationFamily,
    PhysicalMutationPayloadDigest, PhysicalMutationRequestFingerprint,
    PhysicalMutationRequestScope, PhysicalMutationSecurityBasis,
};
use crate::physical_runtime::{
    AdmittedPhysicalRecordFormat, CheckpointMemoryLimit, FilesystemMediaAdmission,
    GroupCommitDelay, GroupCommitLimit, IdempotencyRetentionGenerations,
    LiveIdempotencyBindingLimit, PendingUnresolvedMutationLimit, PhysicalCheckpointPolicy,
    PhysicalDurabilityDeclaration, PhysicalIdempotencyPolicy, PhysicalMutationIdempotencyMaterial,
    PhysicalOperationIdentity, PhysicalRecordAccessPolicy, PhysicalRecordFormatDeclaration,
    PhysicalRecordId, PhysicalRecordInitialization, PhysicalRecordPlacementPolicy,
    PhysicalRuntimeAdmission, PhysicalStore, PhysicalWalPolicy, PhysicalWorkGeneration,
    PhysicalWorkIdentity, PhysicalWorkPreEffectDenial, RetainedWalTailLimit, WalSegmentByteLimit,
    WalSegmentInventoryLimit,
};
use std::num::{NonZeroU32, NonZeroU64};
use worth_proof::TransitionOutcome;
use worth_store_physical_backend::FilesystemAccessPosture;
use worth_store_physical_format::PersistedRecordIdentity;

fn nz32(v: u32) -> NonZeroU32 {
    NonZeroU32::new(v).unwrap()
}

fn nz64(v: u64) -> NonZeroU64 {
    NonZeroU64::new(v).unwrap()
}

fn test_journal() -> OrderedJournalName {
    OrderedJournalName::new("disposition-test").unwrap()
}

fn test_entry(position: u64) -> OrderedJournalEntry {
    OrderedJournalEntry {
        position,
        record: PhysicalRecordId::from_persisted(
            PersistedRecordIdentity::new([1u8; 16], 1).unwrap(),
        ),
        payload_sha256: [0xAB; 32],
        payload_bytes: 16,
    }
}

struct TestMutationBasis {
    idempotency: PhysicalMutationIdempotencyKeyIdentity,
    fingerprint: PhysicalMutationRequestFingerprint,
    mutation: PhysicalMutationIdentity,
}

impl TestMutationBasis {
    fn no_effect(
        &self,
        cause: NoEffect,
        detail: Option<PreSeal>,
    ) -> ProvenNoEffectPhysicalMutation {
        let mut fate = ProvenNoEffectPhysicalMutation::before_group_seal(
            self.idempotency,
            self.fingerprint,
            self.mutation,
            cause,
        );
        if let Some(detail) = detail {
            fate = fate.with_admission_detail(detail);
        }
        fate
    }

    fn indeterminate(&self) -> IndeterminatePhysicalMutation {
        IndeterminatePhysicalMutation::possible_effect(
            self.mutation,
            self.idempotency,
            self.fingerprint,
            PhysicalMutationIndeterminateStage::WalAppend,
            0,
        )
    }
}

fn test_basis() -> TestMutationBasis {
    let root = tempfile::tempdir().unwrap();
    let admission =
        PhysicalRuntimeAdmission::new(worth_execution::MonotonicClock::system(), root.path())
            .unwrap();
    let media = match PhysicalStore::admit(admission)
        .unwrap()
        .try_admit_filesystem_media(FilesystemMediaAdmission::production(
            FilesystemAccessPosture::CoordinatedServiceAccount,
        ))
        .into_raw()
    {
        TransitionOutcome::Success(media) => media,
        _ => panic!("test media must admit"),
    };
    let (store, runtime_id) = (media.store_identity(), media.runtime_identity());
    let generation = media.observer().snapshot().unwrap().generation();
    let idempotency_policy = PhysicalIdempotencyPolicy::new(
        IdempotencyRetentionGenerations::new(nz64(4)),
        PendingUnresolvedMutationLimit::new(nz32(8)),
        LiveIdempotencyBindingLimit::new(nz32(16)),
    );
    let basis = media.physical_durability_admission_basis().unwrap();
    let durability = match PhysicalDurabilityDeclaration::builder()
        .group_commit(
            GroupCommitLimit::new(nz32(32)),
            GroupCommitDelay::new(nz64(1)),
        )
        .wal(PhysicalWalPolicy::segmented(
            WalSegmentByteLimit::new(nz64(1 << 20)),
            WalSegmentInventoryLimit::new(nz32(8)),
        ))
        .idempotency(idempotency_policy)
        .checkpoint(PhysicalCheckpointPolicy::fuzzy(
            CheckpointMemoryLimit::new(nz64(4 << 20)),
            RetainedWalTailLimit::new(nz64(8 << 20)),
        ))
        .admit(basis)
        .into_raw()
    {
        TransitionOutcome::Success(policy) => policy,
        _ => panic!("durability policy must admit"),
    };
    let policy = durability.identity();
    let format = AdmittedPhysicalRecordFormat::admit(
        PhysicalRecordFormatDeclaration::builder().admit().unwrap(),
    );
    let placement = PhysicalRecordPlacementPolicy::builder()
        .admit(format)
        .unwrap();
    let access = PhysicalRecordAccessPolicy::builder().admit(format).unwrap();
    let serving = match media
        .initialize_record_store(PhysicalRecordInitialization::new(
            format, placement, access, durability,
        ))
        .into_raw()
    {
        TransitionOutcome::Success(serving) => serving,
        _ => panic!("test record store must initialize"),
    };
    let key = serving
        .record_submission()
        .issue_idempotency_key(PhysicalMutationIdempotencyMaterial::new([0x33; 32]))
        .unwrap();
    serving.close();
    let fingerprint =
        PhysicalMutationRequestFingerprint::derive(PhysicalMutationFingerprintInput {
            store,
            durability_policy: policy,
            scope: PhysicalMutationRequestScope::record_append([0x44; 32]),
            payload: PhysicalMutationPayloadDigest::from_validated_payload([0x55; 32]),
            durability_request: PhysicalMutationDurabilityRequest::StoreCommitDurability,
            operation_family: PhysicalMutationOperationFamily::RecordAppend,
            security_bases: &[PhysicalMutationSecurityBasis::from_admitted_security(
                [0x66; 32],
            )],
        })
        .unwrap();
    let work = PhysicalWorkIdentity::from_instance_owner(
        store,
        runtime_id,
        PhysicalWorkGeneration::from_lifecycle(generation),
        PhysicalOperationIdentity::from_owner_sequence(nz64(1)),
    );
    TestMutationBasis {
        idempotency: key.identity(),
        fingerprint,
        mutation: PhysicalMutationIdentity::from_reserved_operation(work),
    }
}

#[test]
fn indeterminate_and_possible_effect_failures_have_no_refusal_disposition() {
    let basis = test_basis();
    for failure in [
        OrderedJournalBundleFailure::Indeterminate(basis.indeterminate()),
        OrderedJournalBundleFailure::UnresolvedDuplicate,
        OrderedJournalBundleFailure::CompletedWithoutRecords,
        OrderedJournalBundleFailure::CohortLeaderLost {
            effect_possible: true,
        },
    ] {
        assert_eq!(failure.refusal_disposition(), None);
    }
}

#[test]
fn position_conflicts_and_gaps_are_retryable_before_effects() {
    let journal = test_journal();
    for failure in [
        OrderedJournalBundleFailure::Journal {
            journal,
            failure: OrderedJournalPublicationFailure::PositionConflict(test_entry(4)),
        },
        OrderedJournalBundleFailure::Journal {
            journal,
            failure: OrderedJournalPublicationFailure::PositionGap {
                head: 5,
                requested: 7,
            },
        },
        OrderedJournalBundleFailure::Batch(RecordAppendDenial::RecordAnchorConflict),
        OrderedJournalBundleFailure::Preparation(Preparation::Denied(
            PhysicalMutationPreparationDenial::RecordAppend(
                RecordAppendDenial::RecordAnchorConflict,
            ),
        )),
    ] {
        assert_eq!(
            failure.refusal_disposition(),
            Some(Disposition::RetryableBeforeEffects)
        );
    }
}

#[test]
fn proven_no_effect_preserves_media_cancellation_and_budget_postures() {
    let basis = test_basis();
    let admit = NoEffect::AdmissionDeniedBeforeGroupSeal;
    for fate in [
        basis.no_effect(admit, None),
        basis.no_effect(
            admit,
            Some(PreSeal::RecordPlanning(
                RecordAppendDenial::ServingRequiresInspection,
            )),
        ),
        basis.no_effect(
            admit,
            Some(PreSeal::RecordPlanning(
                RecordAppendDenial::PublishedLayoutDamaged,
            )),
        ),
        basis.no_effect(
            admit,
            Some(PreSeal::WalAdmission(WalGroup::Append(
                WalAppend::PreEffect(PhysicalWorkPreEffectDenial::UnhealthyServing),
            ))),
        ),
        basis.no_effect(
            admit,
            Some(PreSeal::WalAdmission(WalGroup::Reservation(
                WalReservation::InspectionRequired,
            ))),
        ),
        basis.no_effect(
            admit,
            Some(PreSeal::WalAdmission(WalGroup::SignalClockUnavailable)),
        ),
        basis.no_effect(
            admit,
            Some(PreSeal::GroupAdmission(
                GroupDenial::IdempotencyReopenedUnresolved,
            )),
        ),
    ] {
        assert_eq!(
            OrderedJournalBundleFailure::ProvenNoEffect(fate.clone()).refusal_disposition(),
            Some(Disposition::MediaOrIntegrityFault)
        );
        assert_eq!(
            OrderedJournalBundleFailure::Journal {
                journal: test_journal(),
                failure: OrderedJournalPublicationFailure::ProvenNoEffect(fate),
            }
            .refusal_disposition(),
            Some(Disposition::MediaOrIntegrityFault)
        );
    }

    for fate in [
        basis.no_effect(NoEffect::CancelledBeforeGroupSeal, None),
        basis.no_effect(NoEffect::WorkerUnavailableBeforeGroupSeal, None),
        basis.no_effect(
            admit,
            Some(PreSeal::RecordPlanning(
                RecordAppendDenial::PublicationAuthorityReleased,
            )),
        ),
        basis.no_effect(
            admit,
            Some(PreSeal::WalAdmission(WalGroup::RuntimeReleased)),
        ),
        basis.no_effect(
            admit,
            Some(PreSeal::GroupAdmission(GroupDenial::AuthorityReleased)),
        ),
    ] {
        assert_eq!(
            OrderedJournalBundleFailure::ProvenNoEffect(fate).refusal_disposition(),
            Some(Disposition::CancelledOrShuttingDown)
        );
    }

    for fate in [
        basis.no_effect(NoEffect::RetentionPressure, None),
        basis.no_effect(
            admit,
            Some(PreSeal::RecordPlanning(
                RecordAppendDenial::BatchByteLimitExceeded {
                    required_bytes: 2048,
                    maximum_bytes: 1024,
                },
            )),
        ),
        basis.no_effect(
            admit,
            Some(PreSeal::GroupAdmission(
                GroupDenial::AggregateBytesExceeded {
                    admitted: 1024,
                    requested: 2048,
                },
            )),
        ),
    ] {
        assert_eq!(
            OrderedJournalBundleFailure::ProvenNoEffect(fate).refusal_disposition(),
            Some(Disposition::PolicyOrBudgetDenied)
        );
    }

    for fate in [
        basis.no_effect(NoEffect::DeadlineElapsedBeforeGroupSeal, None),
        basis.no_effect(NoEffect::ScopeConflict, None),
        basis.no_effect(NoEffect::SourceChanged, None),
        basis.no_effect(admit, Some(PreSeal::PublicationReclaimFenced)),
    ] {
        assert_eq!(
            OrderedJournalBundleFailure::ProvenNoEffect(fate).refusal_disposition(),
            Some(Disposition::RetryableBeforeEffects)
        );
    }
}

#[test]
fn batch_read_and_unresolved_failures_classify_honestly() {
    use OrderedJournalPublicationFailure as Pub;
    use OrderedJournalReadFailure as Read;
    let journal = test_journal();
    let j = |failure| OrderedJournalBundleFailure::Journal { journal, failure };
    for (failure, expected) in [
        (
            OrderedJournalBundleFailure::Batch(RecordAppendDenial::PublishedLayoutDamaged),
            Disposition::MediaOrIntegrityFault,
        ),
        (
            OrderedJournalBundleFailure::Batch(RecordAppendDenial::PublicationAuthorityReleased),
            Disposition::CancelledOrShuttingDown,
        ),
        (
            j(Pub::Unresolved { position: 3 }),
            Disposition::MediaOrIntegrityFault,
        ),
        (
            j(Pub::Read(Read::Damaged)),
            Disposition::MediaOrIntegrityFault,
        ),
        (
            j(Pub::Read(Read::Protection(
                PhysicalReadProtectionDenial::Revoked,
            ))),
            Disposition::CancelledOrShuttingDown,
        ),
        (
            j(Pub::Read(Read::Protection(
                PhysicalReadProtectionDenial::ReclaimFenced,
            ))),
            Disposition::RetryableBeforeEffects,
        ),
        (
            j(Pub::Read(Read::Execution(
                worth_execution::WorkCeilingDenial::Stopped(
                    worth_execution::MapKernelStop::Cancelled,
                ),
            ))),
            Disposition::CancelledOrShuttingDown,
        ),
    ] {
        assert_eq!(failure.refusal_disposition(), Some(expected));
    }
}
