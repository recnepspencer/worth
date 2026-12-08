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
        self.adopt_workspace_root(request, expected, candidate, None)
    }

    /// Select a root and record the adopted modal step in the same movement.
    /// Pass an empty label to record a group without a display label.
    pub fn adopt_workspace_root(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        expected: &crate::branch::ProductBranchObservation,
        candidate: &crate::branch::ProductBranchObservation,
        group_label: Option<&str>,
    ) -> Result<(), super::super::ProductRootAdoptionDenial> {
        self.service()
            .map_err(|_| super::super::ProductRootAdoptionDenial::OwnerUnavailable)?
            .adopt_product_root(request, expected, candidate, group_label)
    }

    pub fn adopted_workspace_group(&self, commit: u64) -> Option<(u64, Option<Arc<str>>)> {
        self.service().ok()?.adopted_workspace_group(commit)
    }

    pub fn recovered_navigation_audits(
        &self,
    ) -> Result<Vec<super::super::RecoveredNavigationAudit>, RuntimeWorldOwnerUnavailable> {
        Ok(self.service()?.recovered_navigation_audits())
    }

    /// Move a personal workspace reference one undo or redo step to `target`:
    /// its head's first parent, or a retained commit whose first parent is its
    /// head. No commit is authored; the reference's generation advances by one.
    /// A protected or shared reference refuses.
    pub fn navigate_product_branch(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        expected: &crate::branch::ProductBranchObservation,
        target: &crate::branch::ProductBranchObservation,
    ) -> Result<crate::branch::ProductBranchObservation, super::super::ProductBranchNavigationDenial>
    {
        self.navigate_workspace(request, expected, target, None)
    }

    /// Move a reference and carry the caller's attribution in the same record.
    pub fn navigate_workspace(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        expected: &crate::branch::ProductBranchObservation,
        target: &crate::branch::ProductBranchObservation,
        principal: Option<super::super::ProductNavigationPrincipal>,
    ) -> Result<crate::branch::ProductBranchObservation, super::super::ProductBranchNavigationDenial>
    {
        self.service()
            .map_err(|_| super::super::ProductBranchNavigationDenial::OwnerUnavailable)?
            .navigate_product_branch(request, expected, target, principal)
    }

    /// Select the exact gesture's forward head on its original parent and
    /// record the whole gesture as one undo step in that same move.
    pub fn adopt_workspace_gesture(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        expected: &crate::branch::ProductBranchObservation,
        candidate: &crate::branch::ProductBranchObservation,
        label: &str,
    ) -> Result<crate::branch::ProductBranchObservation, super::super::ProductBranchNavigationDenial>
    {
        self.service()
            .map_err(|_| super::super::ProductBranchNavigationDenial::OwnerUnavailable)?
            .adopt_workspace_gesture(request, expected, candidate, label)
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
    pub(super) fn service(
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
