use crate::publication::{NoEffectCause, RelationalAttemptProgress};
use crate::recovery::ProductUnpublishedCause;

use super::RuntimeWorldOwnerRoot;

use worth_relational::facade::mvcc::{RelationalPublicationDeferred, RelationalPublicationOutcome};

pub(super) struct RelationalExecutionFailure {
    pub(super) cause: ProductUnpublishedCause,
    pub(super) no_effect: NoEffectCause,
    pub(super) partial: RelationalAttemptProgress,
}

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    /// The Relational publication leg. Publication either retains the exact
    /// component basis or publishes one prepared candidate; creating a branch
    /// is a separate owner operation and never reaches this path.
    pub(super) fn execute_relational(
        &self,
        execution: worth_execution::ExecutionRequest<'_, '_>,
        attempt: &mut crate::publication::ReservedCompositePublicationAttempt,
        cancellation: &crate::publication::RuntimeWorldCancellationToken,
    ) -> Result<RelationalAttemptProgress, RelationalExecutionFailure> {
        match attempt.plan().relational().posture() {
            crate::publication::RelationalComponentPlanPosture::RetainExact => {
                Ok(RelationalAttemptProgress::untouched())
            }
            crate::publication::RelationalComponentPlanPosture::PublishPrepared => {
                if self.state.durable.is_some() && attempt.custody_mut().has_blob_promotion() {
                    return Err(pre_effect_failure(NoEffectCause::OwnerDeniedBeforeEffect));
                }
                // The candidate already owns its publication reservation. The
                // port consults the caller's request at publication; no new
                // backing, speculative work reserve or post-effect refusal is
                // introduced around the prepared publication.
                let candidate = attempt
                    .take_relational_candidate()
                    .ok_or_else(|| pre_effect_failure(NoEffectCause::PreEffectFailure))?;
                attempt.counters_mut().record_relational_owner_contact();
                self.publish_relational_candidate(&execution, attempt, candidate, cancellation)
            }
            crate::publication::RelationalComponentPlanPosture::AdoptSettled => attempt
                .take_settled_relational_adoption()
                .map(|adoption| adoption.into_progress())
                .ok_or_else(|| pre_effect_failure(NoEffectCause::PreEffectFailure)),
        }
    }

    fn publish_relational_candidate(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        attempt: &mut crate::publication::ReservedCompositePublicationAttempt,
        candidate: worth_relational::facade::mvcc::PreparedRelationalCommitCandidate,
        cancellation: &crate::publication::RuntimeWorldCancellationToken,
    ) -> Result<RelationalAttemptProgress, RelationalExecutionFailure> {
        match self
            .publish_relational_with_current_read(execution, attempt, candidate, cancellation)
            .map_err(pre_effect_failure)?
        {
            RelationalPublicationOutcome::RequestStopped(stop) => {
                Err(pre_effect_failure(NoEffectCause::ExecutionRequest(stop)))
            }
            RelationalPublicationOutcome::Performed(performed) => {
                // Persist the owner-issued identity before the settlement
                // service consumes the linear performed capability. An unwind
                // can then repair this exact occurrence without repeating it.
                let (commit_identity, successor_basis) =
                    attempt.record_relational_performed(&performed);
                match self
                    .state
                    .relational_services()
                    .settlement_port()
                    .settle_performed_publication(performed)
                {
                    Ok(result) => Ok(RelationalAttemptProgress::settled(
                        commit_identity,
                        successor_basis,
                        result,
                    )),
                    // The commit is durable and live; only settlement stopped,
                    // so the owner-issued identity names its repair.
                    Err(_) => Ok(RelationalAttemptProgress::settlement_required(
                        commit_identity,
                        successor_basis,
                    )),
                }
            }
            RelationalPublicationOutcome::Stale(_) => {
                Err(pre_effect_failure(NoEffectCause::StaleExpectedProductHead))
            }
            RelationalPublicationOutcome::Denied(denial) => Err(relational_denied(denial)),
            RelationalPublicationOutcome::Deferred(deferred) => {
                Err(pre_effect_failure(deferred_no_effect(deferred)))
            }
            RelationalPublicationOutcome::Interrupted(_)
            | RelationalPublicationOutcome::Failed(_) => {
                Err(pre_effect_failure(NoEffectCause::PreEffectFailure))
            }
            RelationalPublicationOutcome::DurabilityUnresolved(unresolved) => {
                Err(durability_unresolved(unresolved))
            }
        }
    }
}

fn relational_denied(
    denial: worth_relational::facade::mvcc::RelationalPublicationDenial,
) -> RelationalExecutionFailure {
    pre_effect_failure(NoEffectCause::RelationalDenied(std::sync::Arc::new(denial)))
}

fn pre_effect_failure(no_effect: NoEffectCause) -> RelationalExecutionFailure {
    RelationalExecutionFailure {
        cause: ProductUnpublishedCause::SiblingOwnerDenied,
        no_effect,
        partial: RelationalAttemptProgress::untouched(),
    }
}

/// The medium may have made the commit durable, so the attempt keeps it as an
/// owner effect. Nothing was installed live and the Relational owner refuses
/// every later publication until it is reopened, which is what resolves it.
fn durability_unresolved(
    unresolved: worth_relational::facade::durability::RelationalDurabilityUnresolved,
) -> RelationalExecutionFailure {
    RelationalExecutionFailure {
        cause: ProductUnpublishedCause::RelationalDurabilityUnresolved,
        no_effect: NoEffectCause::PreEffectFailure,
        partial: RelationalAttemptProgress::durability_unresolved(unresolved),
    }
}

fn deferred_no_effect(deferred: RelationalPublicationDeferred) -> NoEffectCause {
    match deferred {
        RelationalPublicationDeferred::CompanionRegistrationPending
        | RelationalPublicationDeferred::CompanionRebindRequired
        | RelationalPublicationDeferred::PatchPositionReservationContended
        | RelationalPublicationDeferred::CompanionPreflight(_) => {
            NoEffectCause::RelationalDeferred(deferred)
        }
        RelationalPublicationDeferred::RetentionBackpressure => NoEffectCause::CapacityExhausted,
        RelationalPublicationDeferred::CandidateCapacityExhausted { .. }
        | RelationalPublicationDeferred::PublishedSnapshotCapacityExhausted { .. } => {
            NoEffectCause::PreEffectFailure
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relational_refusal_keeps_unique_invariant_and_archive_evidence() {
        use worth_relational::facade::{
            identity::KindId, indexes::DerivedIndexId, mvcc::RelationalPublicationDenial as Denial,
        };
        let denials = [
            Denial::UniqueFieldIndexUnavailable {
                index_id: DerivedIndexId(17),
                entity_kind_id: KindId(23),
            },
            Denial::StaleInvariantGeneration {
                expected_generation: 7,
                actual_generation: 9,
            },
            Denial::Archived,
        ];
        for denial in denials {
            let failure = relational_denied(denial.clone());
            let no_effect =
                crate::publication::NoEffectCompositePublication::new(failure.no_effect, None);
            assert!(matches!(
                no_effect.cause(),
                NoEffectCause::RelationalDenied(original) if *original == denial
            ));
        }
    }

    #[test]
    fn native_backpressure_keeps_its_retry_condition() {
        assert_eq!(
            deferred_no_effect(RelationalPublicationDeferred::RetentionBackpressure),
            NoEffectCause::CapacityExhausted
        );
        let contention = RelationalPublicationDeferred::PatchPositionReservationContended;
        assert_eq!(
            deferred_no_effect(contention),
            NoEffectCause::RelationalDeferred(contention)
        );
    }

    #[test]
    fn native_companion_stops_keep_their_recovery_reason() {
        let stop = worth_relational::facade::mvcc::CompanionPreflightStop::Execution(
            worth_relational::facade::transactions::RelationalExecutionDenialCause::WorkExhausted,
        );
        for deferred in [
            RelationalPublicationDeferred::CompanionRegistrationPending,
            RelationalPublicationDeferred::CompanionRebindRequired,
            RelationalPublicationDeferred::CompanionPreflight(stop),
        ] {
            assert_eq!(
                deferred_no_effect(deferred),
                NoEffectCause::RelationalDeferred(deferred)
            );
        }
    }
}
