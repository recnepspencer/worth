//! Store's publication failures in Relational's terms: the stop a publisher
//! acts on, its effect fate, and Store's custody-free evidence as the cause.
use worth_relational::facade::durability::{
    DurablePublicationFate as Fate, RelationalDurableMediumFailure as Medium,
    RelationalDurableMediumStop as Stop,
};
use worth_store::physical_runtime::{
    AnchoredRecordPublicationFailure as Anchored, OrderedJournalBundleFailure as Bundle,
    OrderedJournalDenial, OrderedJournalOperationFailure,
    OrderedJournalPublicationFailure as Journal, OrderedJournalReadFailure as Read,
    PhysicalDurabilityGroupAdmissionDenial as Group,
    PhysicalMutationPreSealAdmissionDetail as PreSeal,
    PhysicalMutationPreparationDeferred as Deferred, PhysicalMutationPreparationDenial as Denial,
    PhysicalMutationPreparationRefusal as Refusal, PhysicalMutationProvenNoEffectCause as NoEffect,
    PhysicalReadProtectionDenial as Protection, PhysicalWalGroupAppendFailureCause as Wal,
    ProvenNoEffectPhysicalMutation, RecordAppendDenial,
};

pub(super) fn unavailable(denial: OrderedJournalDenial) -> Fate<Medium> {
    no_effect(Medium::caused_by(Stop::Unavailable, denial))
}

pub(super) fn no_effect(failure: impl Into<Medium>) -> Fate<Medium> {
    Fate::ProvenNoEffect {
        detail: failure.into(),
    }
}

fn unresolved(failure: impl Into<Medium>) -> Fate<Medium> {
    Fate::Indeterminate {
        detail: failure.into(),
    }
}

/// Every journal failure either happened before any effect or leaves the fate
/// to recovery; nothing in between is reported as durable.
pub(super) fn journal(failure: Journal) -> Fate<Medium> {
    if let Some(stop) = failure.request_stop_before_submission() {
        return no_effect(Stop::Request(
            worth_execution::WorkCeilingDenial::Stopped(stop).into(),
        ));
    }
    match failure {
        Journal::OwnedStart(cause) if matches!(*cause, OrderedJournalOperationFailure::Busy) => {
            no_effect(Stop::Busy)
        }
        Journal::EmptyPayload | Journal::AnchorTableFull => no_effect(Stop::Storage),
        Journal::PositionGap { .. } | Journal::PositionConflict(_) => {
            no_effect(Stop::PositionConflict)
        }
        Journal::Unresolved { .. } => no_effect(Stop::Unavailable),
        Journal::Batch(denial) => no_effect(append(denial)),
        Journal::Idempotency(denial) => no_effect(Medium::caused_by(Stop::Unavailable, denial)),
        Journal::Preparation(refusal) => no_effect(preparation(refusal)),
        Journal::ProvenNoEffect(fate) => no_effect(settled(&fate)),
        Journal::Read(failure) => {
            let stop = match &failure {
                Read::Protection(Protection::Revoked) => Stop::Unavailable,
                Read::Protection(Protection::ReclaimFenced) => Stop::Busy,
                Read::Protection(_) => Stop::CapacityExhausted,
                Read::Execution(denial) => Stop::Request((*denial).into()),
                _ => Stop::Storage,
            };
            no_effect(Medium::caused_by(stop, failure))
        }
        Journal::Indeterminate(fate) => unresolved(Medium::caused_by(Stop::Storage, fate.stage())),
        // A failure this build does not know cannot be proven harmless.
        _ => unresolved(Stop::Storage),
    }
}

/// Every led bundle failure maps to Relational's stop and effect fate without
/// dropping Store's structured cause.
pub(super) fn bundle(failure: Bundle) -> Fate<Medium> {
    match failure {
        Bundle::Journal { failure, .. } => journal(failure),
        Bundle::ChunkWrite(failure) => match journal(*failure) {
            Fate::ProvenNoEffect { detail } | Fate::Indeterminate { detail } => no_effect(detail),
            Fate::Committed => unreachable!("failure cannot report commitment"),
        },
        Bundle::ChunkCheckpoint => no_effect(Stop::CapacityExhausted),
        Bundle::OriginalRequestStopped(stop) => no_effect(Stop::Request(
            worth_execution::WorkCeilingDenial::Stopped(stop).into(),
        )),
        Bundle::WriterBusy | Bundle::StagedPredecessor | Bundle::FollowerRefused { .. } => {
            no_effect(Stop::Busy)
        }
        Bundle::PartiallyCommitted { .. } => no_effect(Stop::PositionConflict),
        Bundle::Empty | Bundle::Staging(_) => no_effect(Stop::Storage),
        Bundle::Batch(denial) => no_effect(append(denial)),
        Bundle::Idempotency(denial) => no_effect(Medium::caused_by(Stop::Unavailable, denial)),
        Bundle::Preparation(refusal) => no_effect(preparation(refusal)),
        Bundle::ProvenNoEffect(fate) => no_effect(settled(&fate)),
        Bundle::Indeterminate(fate) => unresolved(Medium::caused_by(Stop::Storage, fate.stage())),
        Bundle::UnresolvedDuplicate | Bundle::CompletedWithoutRecords => unresolved(Stop::Storage),
        // A failure this build does not know cannot be proven harmless.
        _ => unresolved(Stop::Storage),
    }
}

pub(super) fn anchored(failure: Anchored) -> Fate<Medium> {
    match failure.into_publication_fate() {
        Fate::Committed => unreachable!("a publication failure cannot report commitment"),
        Fate::ProvenNoEffect { detail } => no_effect(match detail {
            Anchored::PublicationBusy => Stop::Busy.into(),
            Anchored::GenerationConflict { .. } => Stop::PositionConflict.into(),
            Anchored::Unresolved => Stop::Unavailable.into(),
            Anchored::Batch(denial) => append(denial),
            Anchored::Idempotency(denial) => Medium::caused_by(Stop::Unavailable, denial),
            Anchored::Preparation(refusal) => preparation(refusal),
            Anchored::ProvenNoEffect(fate) => settled(&fate),
            _ => Stop::Storage.into(),
        }),
        Fate::Indeterminate { detail } => unresolved(match detail {
            Anchored::Indeterminate(fate) => Medium::caused_by(Stop::Storage, fate.stage()),
            _ => Stop::Storage.into(),
        }),
    }
}

fn append(denial: RecordAppendDenial) -> Medium {
    let stop = append_stop(&denial);
    Medium::caused_by(stop, denial)
}

fn preparation(refusal: Refusal) -> Medium {
    let stop = match &refusal {
        Refusal::Denied(Denial::RecordAppend(denial)) => append_stop(denial),
        Refusal::Denied(Denial::IdempotencyConflict | Denial::IdempotencyExpired) => {
            Stop::PositionConflict
        }
        Refusal::Deferred(
            Deferred::PreparedRecordSlots { .. }
            | Deferred::PreparedPayloadBytes { .. }
            | Deferred::PendingUnresolvedLimitReached
            | Deferred::LiveBindingLimitReached,
        ) => Stop::CapacityExhausted,
        Refusal::Stale(_) | Refusal::RebindRequired(_) => Stop::Unavailable,
        Refusal::Failed(_) => Stop::Storage,
    };
    Medium::caused_by(stop, refusal)
}

fn append_stop(denial: &RecordAppendDenial) -> Stop {
    match denial {
        RecordAppendDenial::BatchByteLimitExceeded {
            required_bytes,
            maximum_bytes,
        } => Stop::EntryTooLarge {
            entry_bytes: *required_bytes,
            maximum_bytes: *maximum_bytes,
        },
        RecordAppendDenial::PhysicalPressure
        | RecordAppendDenial::RetentionPressure
        | RecordAppendDenial::PlanningAllocationUnavailable { .. }
        | RecordAppendDenial::ArenaAllocationUnavailable(_)
        | RecordAppendDenial::ResidencyUnavailable(_) => Stop::CapacityExhausted,
        RecordAppendDenial::ServingRequiresInspection
        | RecordAppendDenial::PublicationAuthorityReleased => Stop::Unavailable,
        RecordAppendDenial::RecordAnchorConflict => Stop::PositionConflict,
        _ => Stop::Storage,
    }
}

fn settled(fate: &ProvenNoEffectPhysicalMutation) -> Medium {
    let stop = match fate.cause() {
        NoEffect::CancelledBeforeGroupSeal => Stop::Request(
            worth_execution::WorkCeilingDenial::Stopped(worth_execution::MapKernelStop::Cancelled)
                .into(),
        ),
        NoEffect::DeadlineElapsedBeforeGroupSeal => Stop::DeadlineElapsed,
        NoEffect::WorkerUnavailableBeforeGroupSeal => Stop::Unavailable,
        NoEffect::AdmissionDeniedBeforeGroupSeal => fate
            .admission_detail()
            .map_or(Stop::Storage, admission_stop),
        NoEffect::ScopeConflict => Stop::Busy,
        NoEffect::SourceChanged => Stop::PositionConflict,
        NoEffect::RetentionPressure => Stop::CapacityExhausted,
        NoEffect::WalAppendDidNotStart => Stop::Storage,
    };
    match fate.admission_detail() {
        Some(detail) => Medium::caused_by(stop, detail.clone()),
        None => Medium::caused_by(stop, fate.cause()),
    }
}

fn admission_stop(detail: &PreSeal) -> Stop {
    match detail {
        PreSeal::RecordPlanning(denial) => append_stop(denial),
        PreSeal::PublicationReclaimFenced => Stop::Busy,
        PreSeal::GroupAdmission(Group::AggregateBytesExceeded {
            admitted,
            requested,
        }) => Stop::EntryTooLarge {
            entry_bytes: *requested,
            maximum_bytes: *admitted,
        },
        PreSeal::WalAdmission(Wal::RuntimeReleased | Wal::SignalClockUnavailable)
        | PreSeal::GroupAdmission(
            Group::AuthorityReleased
            | Group::IdempotencyAuthorityReleased
            | Group::ForeignRuntime
            | Group::IdempotencyReopenedUnresolved,
        ) => Stop::Unavailable,
        PreSeal::WalAdmission(_) | PreSeal::GroupAdmission(_) => Stop::Storage,
    }
}
