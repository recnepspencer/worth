use super::super::ports::RuntimeWorldBranchService;
use super::super::RuntimeWorldOwnerUnavailable;
use std::sync::{Arc, Weak};

/// Weak access to the owning World's branch service.
#[derive(Clone)]
pub struct RuntimeWorldBranchPort {
    owner: Weak<dyn RuntimeWorldBranchService + Send + Sync>,
}
impl RuntimeWorldBranchPort {
    /// Hold a live checkout while a session targets this occurrence.
    pub fn check_out_branch(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        occurrence: crate::identity::ProductBranchIncarnation,
    ) -> Result<crate::branch::ProductBranchCheckout, crate::branch::ProductBranchCheckoutDenial>
    {
        self.service()
            .map_err(|_| crate::branch::ProductBranchCheckoutDenial::Unavailable)?
            .check_out_branch(request, occurrence)
    }
    /// Archive an inactive branch while keeping its exact ancestry and pins.
    pub fn archive_branch(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        occurrence: crate::identity::ProductBranchIncarnation,
    ) -> Result<
        crate::branch::ProductBranchReferenceSnapshot,
        crate::branch::RuntimeWorldBranchArchiveDenial,
    > {
        self.service()
            .map_err(|_| crate::branch::RuntimeWorldBranchArchiveDenial::OwnerUnavailable)?
            .archive_branch(request, occurrence)
    }

    /// Acquire exact retained read/fork custody without activating an archive.
    pub fn observe_archived_branch(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        occurrence: crate::identity::ProductBranchIncarnation,
    ) -> Result<
        crate::branch::ProductBranchObservation,
        crate::branch::RuntimeWorldBranchArchiveDenial,
    > {
        self.service()
            .map_err(|_| crate::branch::RuntimeWorldBranchArchiveDenial::OwnerUnavailable)?
            .observe_archived_branch(request, occurrence)
    }

    /// The installed root selector. This observation retains no history or lease.
    pub fn root_product_occurrence(&self) -> Option<crate::identity::ProductBranchIncarnation> {
        self.owner.upgrade()?.root_product_occurrence()
    }

    /// Select the candidate's actual branch reference under both exact heads.
    pub fn adopt_product_root(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        expected: &crate::branch::ProductBranchObservation,
        candidate: &crate::branch::ProductBranchObservation,
    ) -> Result<(), super::super::ProductRootAdoptionDenial> {
        self.service()
            .map_err(|_| super::super::ProductRootAdoptionDenial::OwnerUnavailable)?
            .adopt_product_root(request, expected, candidate)
    }

    /// Burn a descriptive name coordinate from the actual branch-incarnation
    /// issuer. Creation reserves its destination later from that same issuer;
    /// its durable original therefore bounds every name used for owner effects.
    /// This coordinate grants no permission to create or move a branch.
    pub fn reserve_creation_name_ordinal(
        &self,
    ) -> Result<
        u64,
        super::super::RuntimeWorldServiceDenial<crate::branch::RuntimeWorldBranchAdmissionDenial>,
    > {
        self.service()?
            .reserve_creation_name_ordinal()
            .map_err(super::super::RuntimeWorldServiceDenial::Denied)
    }

    /// Lend the same durable World's final source while the original Home
    /// owner publishes its descriptor. The callback must not reenter this cell.
    pub fn with_home_program_binding<R>(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        expected: &crate::branch::ProductBranchObservation,
        required: &worth_proof::HomeProgramTransitionRequired,
        successor: &worth_proof::AdmittedHomeProgramTransitionSuccessor<
            &worth_foundational::facade::ApplicationHomeBinding,
        >,
        handoff: impl for<'owner> FnOnce(super::super::PreparedWorldHomeProgramBinding<'owner>) -> R,
    ) -> Result<R, super::super::WorldHomeProgramBindingDenial> {
        let service = self
            .service()
            .map_err(|_| super::super::WorldHomeProgramBindingDenial::OwnerUnavailable)?;
        let mut handoff = Some(handoff);
        let mut result = None;
        service.with_home_program_binding(
            request,
            expected,
            required,
            successor,
            &mut |prepared| {
                result = Some(handoff
                    .take()
                    .expect("the original final-source guard lends once")(
                    prepared
                ));
            },
        )?;
        Ok(result.expect("a successful final-source guard invokes its handoff"))
    }

    /// Resume the SAME durable creation. Existing inspection views must be dropped.
    /// A cold-recovered creation takes the one decision its owners recorded:
    /// a performed original continues to its exact forks, an effect-free one
    /// releases. A handle from an earlier Home incarnation refuses as stale.
    pub fn resume_creation(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        handle: &crate::recovery::ProductUnpublishedRecoveryHandle,
        cancellation: &crate::publication::RuntimeWorldCancellationToken,
    ) -> Result<
        super::super::ports::RuntimeWorldBranchCreationOutcome,
        crate::recovery::RuntimeWorldRecoveryDenial,
    > {
        let owner = self
            .service()
            .map_err(crate::recovery::RuntimeWorldRecoveryDenial::OwnerUnavailable)?;
        owner.resume_creation(execution, handle, cancellation)
    }

    /// Admit exact retained truth without claiming its source head is current.
    /// No destination is reserved and no component fork runs during admission.
    pub fn admit_retained_branch_source(
        &self,
        source: &crate::branch::ProductBranchObservation,
    ) -> Result<
        crate::branch::RetainedProductBranchCreationSource,
        super::super::RuntimeWorldServiceDenial<crate::branch::RuntimeWorldBranchAdmissionDenial>,
    > {
        self.service()?
            .admit_retained_branch_source(source)
            .map_err(super::super::RuntimeWorldServiceDenial::Denied)
    }

    /// Inspect the retained exact source under the original execution request.
    pub fn admit_retained_branch_source_with_request(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        source: &crate::branch::ProductBranchObservation,
    ) -> Result<
        crate::branch::RetainedProductBranchCreationSource,
        crate::branch::RuntimeWorldRetainedBranchAdmissionDenial,
    > {
        use crate::branch::RuntimeWorldRetainedBranchAdmissionDenial as Denial;
        request.consult().map_err(Denial::Request)?;
        self.admit_retained_branch_source(source)
            .map_err(Denial::Branch)
    }

    /// Create independent component forks from the admitted retained source.
    /// This process-local profile requires ForkExact for both components and
    /// Signal's original exact-source admission. Partial effects retain the
    /// ordinary World recovery and cleanup owners.
    pub fn create_product_branch_from_retained_source(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        source: crate::branch::RetainedProductBranchCreationSource,
        intent: crate::branch::ProductBranchCreationIntent,
        cancellation: &crate::publication::RuntimeWorldCancellationToken,
    ) -> Result<
        super::super::ports::RuntimeWorldBranchCreationOutcome,
        super::super::RuntimeWorldServiceDenial<crate::branch::RuntimeWorldBranchAdmissionDenial>,
    > {
        self.service()?
            .create_product_branch(
                super::super::ports::RuntimeWorldBranchCreationRequest::retained(
                    execution,
                    source,
                    intent,
                    cancellation,
                ),
            )
            .map_err(super::super::RuntimeWorldServiceDenial::Denied)
    }

    pub(in crate::lifecycle) fn new(
        owner: Weak<dyn RuntimeWorldBranchService + Send + Sync>,
    ) -> Self {
        Self { owner }
    }
    fn service(
        &self,
    ) -> Result<Arc<dyn RuntimeWorldBranchService + Send + Sync>, RuntimeWorldOwnerUnavailable>
    {
        let service = self
            .owner
            .upgrade()
            .ok_or_else(RuntimeWorldOwnerUnavailable::new)?;
        if !service.is_available() {
            return Err(RuntimeWorldOwnerUnavailable::new());
        }
        Ok(service)
    }
    pub fn create_product_branch(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        source: crate::branch::ProductBranchObservation,
        intent: crate::branch::ProductBranchCreationIntent,
        cancellation: &crate::publication::RuntimeWorldCancellationToken,
    ) -> Result<
        super::super::ports::RuntimeWorldBranchCreationOutcome,
        super::super::RuntimeWorldServiceDenial<crate::branch::RuntimeWorldBranchAdmissionDenial>,
    > {
        self.service()?
            .create_product_branch(super::super::ports::RuntimeWorldBranchCreationRequest::new(
                execution,
                source,
                intent,
                cancellation,
            ))
            .map_err(super::super::RuntimeWorldServiceDenial::Denied)
    }
    /// Directory creation consumes the selected branch owner's actual programme proof.
    pub fn create_home_product_branch(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        request: super::super::RuntimeWorldHomeBranchCreationRequest,
        cancellation: &crate::publication::RuntimeWorldCancellationToken,
    ) -> Result<
        super::super::ports::RuntimeWorldBranchCreationOutcome,
        super::super::RuntimeWorldServiceDenial<crate::branch::RuntimeWorldBranchAdmissionDenial>,
    > {
        self.service()?
            .create_product_branch(
                super::super::ports::RuntimeWorldBranchCreationRequest::home(
                    execution,
                    request,
                    cancellation,
                ),
            )
            .map_err(super::super::RuntimeWorldServiceDenial::Denied)
    }

    pub fn retire_product_branch_with_request(
        &self,
        observed: &crate::branch::ProductBranchObservation,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<
        crate::branch::ProductBranchRetirementReport,
        super::super::RuntimeWorldServiceDenial<crate::branch::RuntimeWorldBranchRetirementDenial>,
    > {
        self.service()?
            .retire_product_branch_with_request(observed, execution)
            .map_err(super::super::RuntimeWorldServiceDenial::Denied)
    }
}

#[derive(Debug)]
pub enum ProductRootAdoptionDenial {
    OwnerUnavailable,
    Busy,
    RootReplaced,
    HeadMoved,
    CandidateSourceMismatch,
    Stopped(worth_execution::MapKernelStop),
    Branch(crate::branch::RuntimeWorldBranchAdmissionDenial),
    Durable(crate::durability::WorldDurableMediumDenial),
    RecoveryRequired,
}

use worth_execution::report::Disposition::{CorrectInput, Escalate, Retry};
use worth_execution::report::RetryHint::{AfterBackoff, AfterBasisAdvance, WithFreshAuthority};

crate::denial_report::world_denial_report!(ProductRootAdoptionDenial, "root_adoption", {
    Self::OwnerUnavailable => (
        "owner_unavailable",
        "The World product root owner is unavailable.",
        (Unavailable, Retry(WithFreshAuthority))
    ),
    Self::Busy => ("busy", "The World product root is busy.", (Conflict, Retry(AfterBackoff))),
    Self::RootReplaced => (
        "root_replaced",
        "The World product root has been replaced.",
        (Conflict, Retry(WithFreshAuthority))
    ),
    Self::HeadMoved => (
        "head_moved",
        "The World product root head moved.",
        (Conflict, Retry(AfterBasisAdvance))
    ),
    Self::CandidateSourceMismatch => (
        "candidate_source_mismatch",
        "The root adoption candidate does not match the selected source.",
        (InvalidInput, CorrectInput)
    ),
    Self::Stopped(cause) => (
        "stopped",
        "Execution stopped World product root adoption.",
        (with crate::denial_report::kernel_stop_posture(*cause)); cause
    ),
    Self::Branch(cause) => (
        "branch",
        "Branch admission refused World product root adoption.",
        (from cause)
    ),
    Self::Durable(cause) => (
        "durable",
        "The durable medium refused World product root adoption.",
        (from cause)
    ),
    Self::RecoveryRequired => (
        "recovery_required",
        "Recover the previous World product root adoption before proceeding.",
        (Indeterminate, Escalate)
    ),
});
