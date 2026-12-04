//! Live reservation of original World attempts for one complete Home plan.
use worth_execution::{ExecutionArray, ExecutionMemoryReservation};
use worth_foundational::facade::{
    CompositeAttemptAssociation, HomeProgramTransitionPlanDescription,
    HomeProgramTransitionStepAssociation,
};

/// Descriptive canonical affinity, without permission to execute an owner.
pub fn home_transition_caller_association_commitment(
    request: &worth_execution::ExecutionRequest<'_, '_>,
    plan: &HomeProgramTransitionPlanDescription,
    step: HomeProgramTransitionStepAssociation,
    original: &CompositeAttemptAssociation,
) -> Result<[u8; 32], crate::durability::WorldDurableMediumDenial> {
    use worth_foundational::Sha256Digest;
    let bytes =
        crate::durability::encode_home_transition_association(request, plan, step, original)?;
    Ok({
        let mut digest = Sha256Digest::default();
        digest.update(bytes.elements());
        digest.finish()
    })
}

/// Only the verified Home receiver supplies an original assigned open.
pub(crate) struct HomeTransitionOpenAssignment {
    pub(crate) attempt: crate::identity::CompositePublicationAttemptIdentity,
    pub(crate) association: ExecutionArray<u8>,
    pub(crate) original_program_revision: [u8; 32],
}

impl HomeTransitionOpenAssignment {
    /// Every positioned step owns a Native effect. Only the target may advance Signal.
    pub(crate) fn admit_component_intent(
        plan: &HomeProgramTransitionPlanDescription,
        step: u32,
        intent: &super::CompositeComponentIntent,
    ) -> Result<(), super::WorldOpenAttemptRefusal> {
        if !intent.changes_relational()
            || (intent.changes_signal() && step != plan.target_meaning().step())
        {
            return Err(super::WorldOpenAttemptRefusal::IdentityScope);
        }
        Ok(())
    }
}

/// The Home intent may describe these assignments, but only World issues them.
/// The actual operation keeps owner close from retiring a still-publishing plan.
#[derive(Debug)]
pub struct ReservedWorldHomeTransitionAssignments {
    pub(crate) description: HomeProgramTransitionPlanDescription,
    pub(crate) assignments: ExecutionArray<CompositeAttemptAssociation>,
    pub(crate) predecessor: crate::branch::ProductBranchObservation,
    pub(crate) _operation: crate::lifecycle::owner::RuntimeWorldOperationReservation,
    pub(crate) _names_memory: Option<ExecutionMemoryReservation>,
    pub(crate) steps: ExecutionArray<std::sync::Mutex<Option<WorldHomeTransitionStepReservation>>>,
}

/// One World-issued attempt can enter the original durable-open path once.
/// The token is not a declaration that its intent or any step is durable.
#[derive(Debug)]
pub struct WorldHomeTransitionStepReservation {
    pub(crate) attempt: crate::identity::CompositePublicationAttemptIdentity,
    pub(crate) plan: [u8; 32],
    pub(crate) step: u32,
    pub(crate) caller_association: [u8; 32],
}
impl WorldHomeTransitionStepReservation {
    pub fn caller_association_commitment(&self) -> [u8; 32] {
        self.caller_association
    }
}

impl ReservedWorldHomeTransitionAssignments {
    pub fn description(&self) -> &HomeProgramTransitionPlanDescription {
        &self.description
    }
    pub fn assignments(&self) -> &[CompositeAttemptAssociation] {
        self.assignments.elements()
    }
    pub fn predecessor(&self) -> &crate::branch::ProductBranchObservation {
        &self.predecessor
    }
    pub fn take_step(&self, step: u32) -> Option<WorldHomeTransitionStepReservation> {
        self.steps
            .elements()
            .get(step as usize)?
            .lock()
            .unwrap_or_else(|cause| cause.into_inner())
            .take()
    }
}

#[derive(Debug)]
pub enum WorldHomeTransitionReservationRefusal {
    Association(crate::durability::WorldDurableMediumDenial),
    NotHomeBound,
    UnboundTransitionOwner,
    Admission(worth_proof::HomeProgramTransitionAdmissionDenial),
    Source(crate::publication::NoEffectCompositePublication),
    SourceMismatch,
    Identity(crate::identity::RuntimeWorldIdentityExhaustion),
    Request(worth_execution::WorkCeilingDenial),
    Backing(worth_execution::ExecutionRequestArrayDenial),
    CapacityOverflow,
}

use worth_execution::report::Disposition::{CorrectInput, Final, Reauthorize};

crate::denial_report::world_denial_report!(WorldHomeTransitionReservationRefusal, "home_transition_reservation", {
    Self::Association(cause) => (
        "association",
        "The durable medium refused the transition association.",
        (from cause)
    ),
    Self::NotHomeBound => (
        "not_home_bound",
        "A World Home transition requires an attached Home.",
        (InvalidInput, CorrectInput)
    ),
    Self::UnboundTransitionOwner => (
        "unbound_transition_owner",
        "The World must bind the Home transition owner first.",
        (Authorization, Reauthorize)
    ),
    Self::Admission(cause) => (
        "admission",
        "Admission refused the World Home transition reservation.",
        (with crate::denial_report::home_transition_admission(cause))
    ),
    Self::Source(cause) => (
        "source",
        "The publication source could not reserve the World Home transition.",
        (from cause)
    ),
    Self::SourceMismatch => (
        "source_mismatch",
        "The World transition source disagrees with the reservation.",
        (InvalidInput, CorrectInput)
    ),
    Self::Identity(cause) => (
        "identity",
        "The World could not issue a Home transition identity.",
        (from cause)
    ),
    Self::Request(cause) => (
        "request",
        "The execution request stopped World Home transition reservation.",
        (from cause)
    ),
    Self::Backing(cause) => (
        "backing",
        "The World Home transition reservation backing was refused.",
        (with crate::denial_report::array_posture(cause)); crate::denial_report::array_source(cause)
    ),
    Self::CapacityOverflow => (
        "capacity_overflow",
        "The World Home transition reservation capacity overflowed.",
        (Exhausted, Final)
    ),
});
