//! Before-service acknowledgement changes meaning on the same World medium.
use crate::durability::{WorldDurableHomeBinding, WorldDurableMediumBinding};
use worth_proof::{
    HomeProgramTransitionAuthority, HomeProgramTransitionBindingCommitted,
    HomeProgramTransitionRequired,
};

#[derive(Debug)]
pub enum WorldHomeProgramBindingDenial {
    OwnerUnavailable,
    ForeignOwner,
    StaleIncarnation,
    NotHomeBound,
    AlreadyBound,
    Busy,
    SourceChanged,
    Admission(worth_proof::HomeProgramTransitionAdmissionDenial),
    Readmission(crate::durability::WorldReadmissionDenial),
}

/// Issued only inside the actual final product-source guard. It owns no port
/// and cannot escape the callback or be used to supply a different revision.
pub struct PreparedWorldHomeProgramBinding<'owner> {
    medium: &'owner WorldDurableMediumBinding,
    required: &'owner HomeProgramTransitionRequired,
    authority: &'owner HomeProgramTransitionAuthority,
    successor: WorldDurableHomeBinding,
    _reservation: crate::durability::HomeProgramBindingReservation<'owner>,
}
impl<'owner> PreparedWorldHomeProgramBinding<'owner> {
    pub(in crate::lifecycle) fn prepare(
        medium: &'owner WorldDurableMediumBinding,
        expected: &crate::branch::ProductBranchObservation,
        required: &'owner HomeProgramTransitionRequired,
        successor: &worth_proof::AdmittedHomeProgramTransitionSuccessor<
            &worth_foundational::facade::ApplicationHomeBinding,
        >,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Self, WorldHomeProgramBindingDenial> {
        use WorldHomeProgramBindingDenial as Denial;
        let binding = medium.binding();
        let authority = binding.transition_authority().ok_or(Denial::NotHomeBound)?;
        authority
            .admit_successor(required, successor)
            .map_err(Denial::Admission)?;
        let revision = *successor.binding().selected().revision().bytes();
        let attempt = expected
            .publication_attempt()
            .ok_or(Denial::SourceChanged)?;
        let owner = attempt
            .owner_identity()
            .durable()
            .ok_or(Denial::NotHomeBound)?;
        if owner != binding.owner() {
            return Err(Denial::ForeignOwner);
        }
        let through =
            worth_foundational::facade::DurableCompositePublicationAttemptIdentity::from_recorded(
                owner,
                attempt.ordinal(),
            );
        let successor = binding
            .successor(revision, through, request)
            .map_err(Denial::Readmission)?;
        let reservation = medium.reserve_home_program_binding()?;
        Ok(Self {
            medium,
            required,
            authority,
            successor,
            _reservation: reservation,
        })
    }

    /// Install exact intent membership before publishing the descriptor acknowledgement.
    pub fn prepare_program_history(
        mut self,
        steps: impl ExactSizeIterator<
            Item = worth_foundational::facade::HomeProgramTransitionProgramStep,
        >,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Self, WorldHomeProgramBindingDenial> {
        self.successor = self
            .successor
            .prepare_program_history(steps, request)
            .map_err(WorldHomeProgramBindingDenial::Readmission)?;
        Ok(self)
    }

    pub fn acknowledge(
        self,
        acknowledgement: &HomeProgramTransitionBindingCommitted,
    ) -> Result<(), WorldHomeProgramBindingDenial> {
        self.authority
            .admit_binding_committed(self.required, acknowledgement)
            .map_err(WorldHomeProgramBindingDenial::Admission)?;
        self.medium.install_home_binding(self.successor);
        Ok(())
    }
}

use worth_execution::report::Disposition::{CorrectInput, Final, Reauthorize, Retry};
use worth_execution::report::RetryHint::{AfterBackoff, AfterBasisAdvance, WithFreshAuthority};

crate::denial_report::world_denial_report!(WorldHomeProgramBindingDenial, "home_program_binding", {
    Self::OwnerUnavailable => (
        "owner_unavailable",
        "The World program binding owner is unavailable.",
        (Unavailable, Retry(WithFreshAuthority))
    ),
    Self::ForeignOwner => (
        "foreign_owner",
        "The program binding belongs to a different World owner.",
        (Authorization, Reauthorize)
    ),
    Self::StaleIncarnation => (
        "stale_incarnation",
        "The program binding belongs to a stale Home incarnation.",
        (Conflict, Retry(WithFreshAuthority))
    ),
    Self::NotHomeBound => (
        "not_home_bound",
        "A program binding requires an attached World Home.",
        (InvalidInput, CorrectInput)
    ),
    Self::AlreadyBound => (
        "already_bound",
        "The World Home already has a program binding.",
        (Conflict, Final)
    ),
    Self::Busy => (
        "busy",
        "Another operation holds the World program binding.",
        (Conflict, Retry(AfterBackoff))
    ),
    Self::SourceChanged => (
        "source_changed",
        "The World program binding source moved.",
        (Conflict, Retry(AfterBasisAdvance))
    ),
    Self::Admission(cause) => (
        "admission",
        "Admission refused the Home program transition.",
        (with crate::denial_report::home_transition_admission(cause))
    ),
    Self::Readmission(cause) => (
        "readmission",
        "World readmission refused the Home program binding.",
        (from cause)
    ),
});
