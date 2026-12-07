//! Durable selection precedes completion of the same cell's live movement.
use super::CompositePublicationReady;
use crate::branch::ProductBranchReferenceCell;
use crate::durability::{
    WorldDurableArtifact, WorldDurableMediumBinding, WorldDurableMediumDenial,
    WorldDurablePublicationStop,
};
use crate::publication::{PerformedCompositePublication, RuntimeWorldCancellationToken};
use crate::recovery::{ProductUnpublishedCause, ProductUnpublishedOwnerEffects};
use std::sync::Arc;

#[derive(Debug)]
pub enum WorldDurablePublicationDenial {
    ConditionalDefinitionRequired,
    ConditionalDefinitionExpectedProduct,
    BridgeDefinitionOwnerRequired,
    BridgeDefinitionPreparation(
        Box<worth_runtime_bridge::facade::BridgeDurableDefinitionPublicationDenial>,
    ),
    OwnerUnavailable,
    ForeignOwner,
    StaleIncarnation,
    Native(worth_relational::facade::branch::RelationalRecordedComponentRefusal),
    OriginalNativeEvidenceRequired,
    OriginalSignalEvidenceRequired,
    Medium(WorldDurableMediumDenial),
    MovementAdmission,
    /// The installed cross-branch admission refused the commit's head move.
    CrossBranch(crate::head_move::WorldHeadMoveRefusal),
    EvidenceRequired,
    Indeterminate,
    CancelledAfterEffect,
    DeadlineAfterEffect,
    /// The planned Signal leg is not durable, so no owner effect was begun.
    PlannedSignalLeg(WorldDurableMediumDenial),
    /// A mixed attempt's Signal leg is a closure no record can replay; on a
    /// durable medium it refuses before any owner effect.
    UnrecordableSignalLeg,
}

#[derive(Debug)]
#[must_use]
pub enum WorldDurablePublicationOutcome {
    Performed(PerformedCompositePublication),
    Pending(WorldPendingDurablePublication),
    ProductUnpublished(ProductUnpublishedOwnerEffects),
    RecoveryRequired {
        cause: WorldDurablePublicationDenial,
        custody: ProductUnpublishedOwnerEffects,
    },
    /// Refused before any owner effect with nothing durable: the attempt's
    /// open was staged, no WAL member carried it, and the refusal withdrew
    /// it. The attempt retains no recovery custody.
    NoEffect(crate::publication::NoEffectCompositePublication),
}

/// The existing ready attempt and its original capacities remain linear.
/// Dropping the caller exposes the same owner record for recovery.
#[derive(Debug)]
pub struct WorldPendingDurablePublication {
    ready: CompositePublicationReady,
    binding: Arc<WorldDurableMediumBinding>,
    subject: WorldDurableArtifact,
    cell: ProductBranchReferenceCell,
    cancellation: RuntimeWorldCancellationToken,
}

impl CompositePublicationReady {
    pub(crate) fn original_relational_parts(
        &self,
    ) -> Option<(
        worth_relational::facade::history::RelationalCommitIdentity,
        worth_relational::facade::branch::AdmittedRelationalBranchBasis,
        Arc<worth_relational::facade::transactions::CommitResult>,
    )> {
        self.owner_results.settled_relational_parts()
    }

    pub(crate) fn signal_durable_output(
        &self,
    ) -> Option<&worth_signal::facade::durability::SignalDurableAdvanceOutput> {
        self.owner_results.signal().durable_advance_output()
    }
    pub(crate) fn durable_component_intent(
        &self,
    ) -> Option<crate::durability::WorldOpenComponentIntent> {
        self.custody.durable_association()?;
        self.custody.durable_component_intent()
    }
    pub(crate) fn durable_recovery(
        self,
        cause: WorldDurablePublicationDenial,
    ) -> WorldDurablePublicationOutcome {
        WorldDurablePublicationOutcome::RecoveryRequired {
            cause,
            custody: self.custody.retain(
                ProductUnpublishedCause::WorldOccurrenceReadmissionRequired,
                None,
                crate::publication::RetainedCommitDisposition::KeepOriginal,
            ),
        }
    }

    pub(crate) fn begin_durable(
        mut self,
        cell: ProductBranchReferenceCell,
        evidence: crate::durability::WorldOccurrenceOwnerEvidence,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        cancellation: RuntimeWorldCancellationToken,
        clock: &crate::lifecycle::RuntimeWorldClock,
        control: &crate::lifecycle::RuntimeWorldOperationControlForTest,
    ) -> WorldDurablePublicationOutcome {
        // A staged open takes its real receipt before anything depends on it.
        if let Err(stop) = self.custody.acknowledge_staged_open(execution) {
            return self.durable_recovery(match stop {
                WorldDurablePublicationStop::Refused(refusal) => {
                    WorldDurablePublicationDenial::Medium(refusal.into_cause())
                }
                _ => WorldDurablePublicationDenial::Indeterminate,
            });
        }
        let bundled = self.custody.take_bundled_occurrence();
        if let Some(bundled) = &bundled {
            // The occurrence is durable with the commit the follower saw; the
            // settled Relational result must be that same commit.
            let crate::durability::WorldOccurrenceOwnerEvidence::RelationalOnly(settled) =
                &evidence
            else {
                return self.durable_recovery(WorldDurablePublicationDenial::EvidenceRequired);
            };
            if settled != bundled {
                return self.durable_recovery(
                    WorldDurablePublicationDenial::OriginalNativeEvidenceRequired,
                );
            }
        }
        let (binding, subject) = match self.custody.finalize_durable_occurrence(evidence) {
            Ok(prepared) => prepared,
            Err(cause) => {
                return self.durable_recovery(WorldDurablePublicationDenial::Medium(cause))
            }
        };
        if bundled.is_some() {
            // Movement was admitted and the occurrence committed before this
            // call; only its receipt and the head swap remain.
            return WorldPendingDurablePublication {
                ready: self,
                binding,
                subject,
                cell,
                cancellation,
            }
            .advance(execution);
        }
        if binding.occurrence_unresolved() {
            return self.durable_recovery(WorldDurablePublicationDenial::Indeterminate);
        }
        // Genuine Native evidence is retained; no product comparison, permit
        // or occurrence submission has happened. Polling never repeats this.
        control.before_product_compare_for_test();
        if self
            .custody
            .admit_durable_movement(&cell, &self.expected_head, subject.clone())
            .is_err()
        {
            return self.durable_recovery(WorldDurablePublicationDenial::MovementAdmission);
        }
        let cutoff =
            crate::publication::ProductMovementCutoff::new(&cancellation, clock, self.deadline);
        if let Err(cause) = cutoff.check() {
            self.custody.cancel_unsubmitted_movement();
            return self.durable_recovery(match cause {
                crate::publication::ProductMovementCutoffDenial::Cancelled => {
                    WorldDurablePublicationDenial::CancelledAfterEffect
                }
                crate::publication::ProductMovementCutoffDenial::Deadline => {
                    WorldDurablePublicationDenial::DeadlineAfterEffect
                }
            });
        }
        WorldPendingDurablePublication {
            ready: self,
            binding,
            subject,
            cell,
            cancellation,
        }
        .advance(execution)
    }
}

impl WorldPendingDurablePublication {
    pub fn unpublished_recovery_handle(&self) -> crate::recovery::ProductUnpublishedRecoveryHandle {
        self.ready.custody.unpublished_recovery_handle()
    }

    pub fn retain(self) -> ProductUnpublishedOwnerEffects {
        self.ready.custody.retain(
            ProductUnpublishedCause::WorldOccurrencePending,
            None,
            crate::publication::RetainedCommitDisposition::KeepOriginal,
        )
    }

    pub fn advance(
        mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> WorldDurablePublicationOutcome {
        // Each try offers a freshly admitted plan with the occurrence record;
        // a withdrawn offer settles its plan without effect.
        let (expected, commit) = (
            self.ready.expected_head.clone(),
            Arc::clone(&self.ready.commit),
        );
        let offer = self
            .ready
            .custody
            .offer_durable_commit(&expected, &commit, &self.binding);
        let _offer = match offer {
            Ok(offer) => offer,
            Err(cause) => return self.ready.durable_recovery(cause),
        };
        let advanced =
            self.ready
                .custody
                .advance_durable_occurrence(&self.binding, &self.subject, execution);
        if advanced.is_err() {
            self.ready.custody.forget_commit_admission();
        }
        match advanced {
            Ok(()) => {
                let late = if self.cancellation.is_cancelled() {
                    crate::publication::CompositeLateCancellationPosture::RequestedAfterProductMovement
                } else {
                    crate::publication::CompositeLateCancellationPosture::NotRequested
                };
                // The actual witness is already retained by the authoritative
                // cell. Cancellation cannot undo selected durable movement.
                match super::movement::attempt_product_movement(
                    self.ready.into_inputs(),
                    &self.cell,
                    late,
                    None,
                ) {
                    crate::publication::RuntimeWorldPublicationOutcome::Performed(value) => {
                        WorldDurablePublicationOutcome::Performed(value)
                    }
                    crate::publication::RuntimeWorldPublicationOutcome::ProductUnpublished(
                        value,
                    ) => WorldDurablePublicationOutcome::ProductUnpublished(value),
                    crate::publication::RuntimeWorldPublicationOutcome::NoEffect(_) => {
                        unreachable!("selected durable movement")
                    }
                }
            }
            Err(WorldDurablePublicationStop::Pending | WorldDurablePublicationStop::Busy) => {
                WorldDurablePublicationOutcome::Pending(self)
            }
            Err(WorldDurablePublicationStop::Refused(cause)) => self
                .ready
                .durable_recovery(WorldDurablePublicationDenial::Medium(cause.into_cause())),
            Err(
                WorldDurablePublicationStop::Unresolved
                | WorldDurablePublicationStop::BlockedByPriorBarrier {
                    evidence_required: false,
                },
            ) => self
                .ready
                .durable_recovery(WorldDurablePublicationDenial::Indeterminate),
            Err(
                WorldDurablePublicationStop::EvidenceRequired
                | WorldDurablePublicationStop::BlockedByPriorBarrier {
                    evidence_required: true,
                },
            ) => self
                .ready
                .durable_recovery(WorldDurablePublicationDenial::EvidenceRequired),
        }
    }
}

use worth_execution::report::Disposition::{CorrectInput, Escalate, Final, Reauthorize, Retry};
use worth_execution::report::RetryHint::WithFreshAuthority;

crate::denial_report::world_denial_report!(WorldDurablePublicationDenial, "durable_publication", {
    Self::ConditionalDefinitionRequired => (
        "conditional_definition_required",
        "Durable World publication requires a conditional definition.",
        (InvalidInput, CorrectInput)
    ),
    Self::ConditionalDefinitionExpectedProduct => (
        "conditional_definition_expected_product",
        "The conditional definition requires the expected product head.",
        (InvalidInput, CorrectInput)
    ),
    Self::BridgeDefinitionOwnerRequired => (
        "bridge_definition_owner_required",
        "Durable World definition publication requires a Bridge definition owner.",
        (Authorization, Reauthorize)
    ),
    Self::BridgeDefinitionPreparation(cause) => (
        "bridge_definition_preparation",
        "Bridge refused durable World definition preparation.",
        (via crate::denial_report::bridge_definition(cause))
    ),
    Self::OwnerUnavailable => (
        "owner_unavailable",
        "The durable World publication owner is unavailable.",
        (Unavailable, Retry(WithFreshAuthority))
    ),
    Self::ForeignOwner => (
        "foreign_owner",
        "The durable publication belongs to another World owner.",
        (Authorization, Reauthorize)
    ),
    Self::StaleIncarnation => (
        "stale_incarnation",
        "The durable World publication targets a stale branch incarnation.",
        (Conflict, Retry(WithFreshAuthority))
    ),
    Self::Native(cause) => (
        "native",
        "Relational refused the durable publication component.",
        (via crate::denial_report::recorded_component(cause))
    ),
    Self::OriginalNativeEvidenceRequired => (
        "original_native_evidence_required",
        "The original Relational evidence is required to settle the publication.",
        (Indeterminate, Escalate)
    ),
    Self::OriginalSignalEvidenceRequired => (
        "original_signal_evidence_required",
        "The original Signal evidence is required to settle the publication.",
        (Indeterminate, Escalate)
    ),
    Self::Medium(cause) => ("medium", "The durable medium refused World publication.", (from cause)),
    Self::CrossBranch(_) => (
        "cross_branch",
        "The installed cross-branch admission refused the head move.",
        (Invariant, Final)
    ),
    Self::MovementAdmission => (
        "movement_admission",
        "Admission refused the durable World product movement.",
        (Invariant, Escalate)
    ),
    Self::EvidenceRequired => (
        "evidence_required",
        "Evidence is required to settle the original World publication.",
        (Indeterminate, Escalate)
    ),
    Self::Indeterminate => (
        "indeterminate",
        "The durable World publication fate is unresolved.",
        (Indeterminate, Escalate)
    ),
    Self::CancelledAfterEffect => (
        "cancelled_after_effect",
        "The durable World publication was cancelled after a component effect.",
        (Cancelled, Final)
    ),
    Self::DeadlineAfterEffect => (
        "deadline_after_effect",
        "The durable World publication deadline elapsed after a component effect.",
        (DeadlineElapsed, Final)
    ),
    Self::PlannedSignalLeg(cause) => (
        "planned_signal_leg",
        "The planned Signal leg could not be made durable before effect.",
        (from cause)
    ),
    Self::UnrecordableSignalLeg => (
        "unrecordable_signal_leg",
        "The planned Signal leg cannot be recorded for durable World publication.",
        (InvalidInput, CorrectInput)
    ),
});
