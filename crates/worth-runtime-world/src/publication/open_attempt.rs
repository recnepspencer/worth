//! Original preparing custody across the durable-open / Native-preparation seam.
mod original_program;
use super::{ActiveAttemptCustody, ResolvedExpectedProductHead};
use crate::durability::{
    WorldDurableArtifact, WorldDurableMediumBinding, WorldDurableMediumDenial,
    WorldDurablePublicationStop, WorldOpenAttemptRecord,
};
use crate::identity::CompositePublicationAttemptIdentity;
use std::sync::Arc;
use worth_execution::{ExecutionArray, ExecutionRequest};
mod native_preparation;
mod signal_preparation;
pub use native_preparation::{
    WorldNativePreparationDenial, WorldNativePreparationRefusal,
    WorldPreparedPublicationWithoutSignal, WorldQueryNativePreparation,
};
pub use signal_preparation::{WorldPreparedPublicationWithSignal, WorldQuerySignalPreparation};
#[derive(Debug)]
pub enum WorldOpenAttemptRefusal {
    TransitionAdmission(worth_proof::HomeProgramTransitionAdmissionDenial),
    NotHomeBound,
    ProgramSourceOwnerRequired,
    ProgramSource(worth_proof::BranchProgramSourceAdmissionDenial),
    Reservation(super::NoEffectCompositePublication),
    Durable(WorldDurableMediumDenial),
    IdentityScope,
}
#[derive(Debug)]
pub enum WorldOpenAttemptOutcome {
    Opened(WorldOpenedPublicationAttempt),
    Pending(WorldPendingOpenAttempt),
    Unresolved(WorldPendingOpenAttempt),
    EvidenceRequired(WorldPendingOpenAttempt),
    Refused(WorldOpenAttemptRefusal),
}
/// The same issued identities and capacities remain installed before any I/O.
/// Dropping observation preserves a submitted original open in its owner catalog.
#[derive(Debug)]
pub struct WorldPendingOpenAttempt {
    pub(crate) original: WorldOpenAttemptOriginal,
}

/// Same identities and capacities, independent of submitted/readmitted phase.
#[derive(Debug)]
pub(crate) struct WorldOpenAttemptOriginal {
    pub(crate) binding: Arc<WorldDurableMediumBinding>,
    pub(crate) durable_custody: Arc<crate::durability::WorldDurableOpenCustody>,
    pub(crate) subject: WorldDurableArtifact,
    pub(crate) association_bytes: ExecutionArray<u8>,
    pub(crate) identity: CompositePublicationAttemptIdentity,
    pub(crate) resolved: ResolvedExpectedProductHead,
    pub(crate) custody: ActiveAttemptCustody,
    pub(crate) deadline: Option<crate::lifecycle::RuntimeWorldInstant>,
    /// Staged to ride in its canonical commit's WAL member rather than
    /// published alone.
    pub(crate) coalesce: bool,
}
impl WorldOpenAttemptOriginal {
    pub(crate) fn open_record(&self) -> &WorldOpenAttemptRecord {
        self.subject
            .open_attempt()
            .expect("the opened phase retains an actual original open")
    }
}
impl WorldPendingOpenAttempt {
    /// Descriptive reservation coordinates; these cannot publish an occurrence.
    pub fn planned_successor(&self) -> super::PlannedProductReferenceSuccessor {
        super::PlannedProductReferenceSuccessor::from_expected(
            self.original.identity.clone(),
            self.original.resolved.expected(),
            self.unpublished_recovery_handle(),
        )
    }
    pub fn reserved_commit_identity(&self) -> crate::identity::CompositeCommitIdentity {
        self.original.custody.reserved_commit_identity()
    }

    pub fn expected_head(&self) -> &crate::branch::ProductBranchObservation {
        self.original.resolved.expected()
    }

    /// Transfer this same pending original into the World's retained catalog.
    /// Its durable fate remains unresolved until owner settlement decides it.
    pub fn retain(mut self) -> crate::recovery::ProductUnpublishedOwnerEffects {
        self.install_durable_custody();
        self.original.custody.retain_open()
    }

    fn install_durable_custody(&mut self) {
        if !self.original.custody.has_durable_open() {
            self.original
                .custody
                .retain_durable_open(Some(self.original.durable_custody.clone()));
        }
    }
    /// Keep this same conditional-definition original as its typed unpublished outcome.
    pub fn retain_conditional_definition(
        self,
    ) -> crate::publication::RuntimeWorldUnpublishedConditionalDefinition {
        crate::publication::RuntimeWorldUnpublishedConditionalDefinition::from_effects(
            self.retain(),
        )
    }
    pub fn unpublished_recovery_handle(&self) -> crate::recovery::ProductUnpublishedRecoveryHandle {
        self.original.custody.unpublished_recovery_handle()
    }
    /// A caller retaining its own recovery material before Native executes
    /// needs an acknowledged original, with its identities already durable.
    pub fn require_acknowledged_open(mut self) -> Self {
        self.original.coalesce = false;
        self
    }
    pub fn advance(mut self, execution: &ExecutionRequest<'_, '_>) -> WorldOpenAttemptOutcome {
        use crate::durability::Submitted;
        if !self.original.coalesce && self.original.binding.requires_occurrence_follower() {
            return WorldOpenAttemptOutcome::Refused(WorldOpenAttemptRefusal::Durable(
                WorldDurableMediumDenial::Unavailable,
            ));
        }
        self.install_durable_custody();
        let submitted = if self.original.coalesce {
            self.original
                .binding
                .stage(&self.original.subject, execution)
        } else {
            self.original
                .binding
                .publish(&self.original.subject, execution)
                .map(Submitted::Committed)
        };
        match submitted {
            Ok(Submitted::Committed(committed)) => {
                self.original
                    .durable_custody
                    .acknowledge(committed.into_witness());
                WorldOpenAttemptOutcome::Opened(WorldOpenedPublicationAttempt {
                    original: self.original,
                })
            }
            // Nothing is durable yet. The open rides ahead of the attempt's
            // first owner effect, in that effect's WAL member, and is
            // acknowledged from that member's receipt; a pre-effect refusal
            // withdraws it.
            Ok(Submitted::Staged) => {
                WorldOpenAttemptOutcome::Opened(WorldOpenedPublicationAttempt {
                    original: self.original,
                })
            }
            Err(WorldDurablePublicationStop::Pending | WorldDurablePublicationStop::Busy) => {
                WorldOpenAttemptOutcome::Pending(self)
            }
            Err(
                WorldDurablePublicationStop::Unresolved
                | WorldDurablePublicationStop::BlockedByPriorBarrier {
                    evidence_required: false,
                },
            ) => WorldOpenAttemptOutcome::Unresolved(self),
            Err(
                WorldDurablePublicationStop::EvidenceRequired
                | WorldDurablePublicationStop::BlockedByPriorBarrier {
                    evidence_required: true,
                },
            ) => WorldOpenAttemptOutcome::EvidenceRequired(self),
            Err(WorldDurablePublicationStop::Refused(cause)) => {
                self.original.custody.retain_durable_open(None);
                WorldOpenAttemptOutcome::Refused(WorldOpenAttemptRefusal::Durable(
                    cause.into_cause(),
                ))
            }
        }
    }
}
/// A committed original World open; the caller may now bind its association to
/// the consumed validated Native proposal. It is not an owner-effect success.
#[derive(Debug)]
pub struct WorldOpenedPublicationAttempt {
    pub(crate) original: WorldOpenAttemptOriginal,
}
impl WorldOpenedPublicationAttempt {
    pub fn reserved_commit_identity(&self) -> crate::identity::CompositeCommitIdentity {
        self.original.custody.reserved_commit_identity()
    }

    pub fn caller_association_bytes(&self) -> &[u8] {
        self.original.association_bytes.elements()
    }
    pub fn attempt_identity(&self) -> &CompositePublicationAttemptIdentity {
        &self.original.identity
    }
    pub fn expected_head(&self) -> &crate::branch::ProductBranchObservation {
        self.original.resolved.expected()
    }
    pub fn unpublished_recovery_handle(&self) -> crate::recovery::ProductUnpublishedRecoveryHandle {
        self.original.custody.unpublished_recovery_handle()
    }
}

use worth_execution::report::Disposition::{CorrectInput, Reauthorize};

use worth_proof::BranchProgramSourceAdmissionDenial;

crate::denial_report::world_denial_report!(WorldOpenAttemptRefusal, "open_attempt", {
    Self::TransitionAdmission(cause) => (
        "transition_admission",
        "Admission refused the Home transition for this World open.",
        (with crate::denial_report::home_transition_admission(cause))
    ),
    Self::NotHomeBound => (
        "not_home_bound",
        "A durable World publication open requires an attached Home.",
        (InvalidInput, CorrectInput)
    ),
    Self::ProgramSourceOwnerRequired => (
        "program_source_owner_required",
        "A World publication open requires an admitted program source owner.",
        (Authorization, Reauthorize)
    ),
    Self::ProgramSource(BranchProgramSourceAdmissionDenial::SourceMismatch) => (
        "program_source",
        "Admission refused the World publication program source.",
        (InvalidInput, CorrectInput)
    ),
    Self::ProgramSource(BranchProgramSourceAdmissionDenial::ForeignOwner) => (
        "program_source",
        "Admission refused the World publication program source.",
        (Authorization, Reauthorize)
    ),
    Self::Reservation(cause) => (
        "reservation",
        "The World publication open could not reserve capacity.",
        (from cause)
    ),
    Self::Durable(cause) => (
        "durable",
        "The durable medium refused the World publication open.",
        (from cause)
    ),
    Self::IdentityScope => (
        "identity_scope",
        "The open attempt identity is outside the World publication scope.",
        (Authorization, Reauthorize)
    ),
});
