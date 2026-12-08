//! Weak service dispatch and same-original creation resumption, live or recovered.
use super::*;
use crate::branch::{ProductBranchName, RuntimeWorldReferenceDenial};
use crate::identity::ProductBranchIdentity;
impl<D, I, E, Ctx, T> crate::lifecycle::ports::RuntimeWorldBranchService
    for RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    fn root_product_occurrence(&self) -> Option<ProductBranchIncarnation> {
        self.state.branches.root_occurrence()
    }
    fn installed_product_branch(
        &self,
        name: &str,
    ) -> Option<crate::branch::InstalledProductBranchMetadata> {
        let name = ProductBranchName::try_new(name).ok()?;
        let branch = ProductBranchIdentity::issued(self.owner_identity(), name);
        self.state.branches.installed_metadata(&branch)
    }
    fn check_out_branch(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        occurrence: ProductBranchIncarnation,
    ) -> Result<crate::branch::ProductBranchCheckout, crate::branch::ProductBranchCheckoutDenial>
    {
        use crate::branch::ProductBranchCheckoutDenial as Denial;
        let _call = self.try_admit_call().ok_or(Denial::Unavailable)?;
        let cell = self
            .state
            .branches
            .branch_cell_by_lifecycle(occurrence)
            .ok_or(Denial::Unavailable)?;
        admit_branch_gesture(request).map_err(Denial::Request)?;
        cell.check_out()
    }

    fn archive_branch(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        occurrence: ProductBranchIncarnation,
    ) -> Result<ProductBranchReferenceSnapshot, crate::branch::RuntimeWorldBranchArchiveDenial>
    {
        RuntimeWorldOwnerRoot::archive_branch(self, request, occurrence)
    }

    fn install_reference_move_authority(
        &self,
        authority: worth_proof::InstalledReferenceMoveAuthority,
    ) -> bool {
        RuntimeWorldOwnerRoot::install_reference_move_authority(self, authority)
    }

    fn install_head_move_provider(
        &self,
        provider: std::sync::Arc<dyn crate::head_move::RuntimeWorldHeadMoveProvider>,
    ) -> bool {
        self.state.head_moves.set(provider)
    }

    fn install_blob_custody(
        &self,
        world: std::sync::Arc<crate::global_relational::GlobalRelationalWorld>,
    ) -> bool {
        self.state.head_moves.install_blobs(world)
    }

    fn reference_move_scope(
        &self,
        target: &ProductBranchObservation,
        authority: &ProductBranchObservation,
        kind: worth_proof::ReferenceMoveKind,
    ) -> Result<worth_proof::ReferenceMoveScope, RuntimeWorldReferenceDenial> {
        RuntimeWorldOwnerRoot::reference_move_scope(self, target, authority, kind)
    }

    fn admit_reference_move(
        &self,
        target: ProductBranchObservation,
        admitted: &worth_proof::AdmittedReferenceMove,
    ) -> Result<ProductBranchObservation, RuntimeWorldReferenceDenial> {
        RuntimeWorldOwnerRoot::admit_reference_move(self, target, admitted)
    }

    fn branch_protection(
        &self,
        occurrence: ProductBranchIncarnation,
    ) -> Result<crate::branch::BranchProtectionState, RuntimeWorldReferenceDenial> {
        RuntimeWorldOwnerRoot::branch_protection(self, occurrence)
    }

    fn frontier_tag(
        &self,
        occurrence: ProductBranchIncarnation,
    ) -> Result<Option<crate::branch::FrontierTag>, RuntimeWorldReferenceDenial> {
        RuntimeWorldOwnerRoot::frontier_tag(self, occurrence)
    }

    fn set_branch_protection(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        target: &ProductBranchObservation,
        rules: crate::branch::BranchProtection,
    ) -> Result<crate::branch::BranchProtectionState, RuntimeWorldReferenceDenial> {
        RuntimeWorldOwnerRoot::set_branch_protection(self, request, target, rules)
    }

    fn tag_reference(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        sealed: &ProductBranchObservation,
        tagged: &ProductBranchObservation,
        pin: crate::retention::frontier_pin::PinId,
        manifest: &crate::retention::frontier_pin::HomeRootManifest,
    ) -> Result<crate::branch::FrontierTag, RuntimeWorldReferenceDenial> {
        RuntimeWorldOwnerRoot::tag_reference(self, request, sealed, tagged, pin, manifest)
    }

    fn observe_archived_branch(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        occurrence: ProductBranchIncarnation,
    ) -> Result<ProductBranchObservation, crate::branch::RuntimeWorldBranchArchiveDenial> {
        RuntimeWorldOwnerRoot::observe_archived_branch(self, request, occurrence)
    }

    fn adopt_product_root(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        expected: &ProductBranchObservation,
        candidate: &ProductBranchObservation,
        group_label: Option<&str>,
    ) -> Result<(), crate::lifecycle::ProductRootAdoptionDenial> {
        RuntimeWorldOwnerRoot::adopt_product_root(self, request, expected, candidate, group_label)
    }

    fn adopted_workspace_group(&self, commit: u64) -> Option<(u64, Option<std::sync::Arc<str>>)> {
        self.state
            .adopted_groups
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&commit)
            .map(|group| (group.base, group.label.clone()))
    }

    fn recovered_navigation_audits(&self) -> Vec<crate::lifecycle::RecoveredNavigationAudit> {
        self.state
            .recovered_navigation_audits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn navigate_product_branch(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        expected: &ProductBranchObservation,
        target: &ProductBranchObservation,
        principal: Option<crate::lifecycle::ProductNavigationPrincipal>,
    ) -> Result<ProductBranchObservation, crate::lifecycle::ProductBranchNavigationDenial> {
        RuntimeWorldOwnerRoot::navigate_product_branch(
            self, request, expected, target, principal, None,
        )
    }

    fn adopt_workspace_gesture(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        expected: &ProductBranchObservation,
        candidate: &ProductBranchObservation,
        label: &str,
    ) -> Result<ProductBranchObservation, crate::lifecycle::ProductBranchNavigationDenial> {
        RuntimeWorldOwnerRoot::adopt_workspace_gesture(self, request, expected, candidate, label)
    }

    fn with_home_program_binding(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        expected: &ProductBranchObservation,
        required: &worth_proof::HomeProgramTransitionRequired,
        successor: &worth_proof::AdmittedHomeProgramTransitionSuccessor<
            &worth_foundational::facade::ApplicationHomeBinding,
        >,
        handoff: &mut dyn for<'owner> FnMut(
            crate::lifecycle::PreparedWorldHomeProgramBinding<'owner>,
        ),
    ) -> Result<(), crate::lifecycle::WorldHomeProgramBindingDenial> {
        self.bind_current_home_program(request, expected, required, successor, handoff)
    }

    fn reserve_creation_name_ordinal(&self) -> Result<u64, RuntimeWorldBranchAdmissionDenial> {
        self.issue_creation_name_ordinal()
    }

    fn create_product_branch(
        &self,
        request: RuntimeWorldBranchCreationRequest<'_, '_, '_>,
    ) -> Result<RuntimeWorldBranchCreationOutcome, RuntimeWorldBranchAdmissionDenial> {
        match request {
            crate::lifecycle::ports::RuntimeWorldBranchCreationRequest::Memory {
                execution,
                source,
                intent,
                cancellation,
                retained,
            } => {
                self.create_memory_product_branch(execution, source, intent, cancellation, retained)
            }
            crate::lifecycle::ports::RuntimeWorldBranchCreationRequest::Home {
                execution,
                request,
                cancellation,
            } => self.create_durable_product_branch(execution, request, cancellation),
        }
    }

    fn resume_creation(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        handle: &crate::recovery::ProductUnpublishedRecoveryHandle,
        cancellation: &crate::publication::RuntimeWorldCancellationToken,
    ) -> Result<RuntimeWorldBranchCreationOutcome, crate::recovery::RuntimeWorldRecoveryDenial>
    {
        use crate::recovery::RuntimeWorldRecoveryDenial as Denial;
        self.state.recovery.admit_handle(handle)?;
        // A cold-recovered original has no live driver; its owners decided it.
        if let Some(claim) = self.state.recovery.claim_recovered_creation(handle)? {
            return self.resolve_recovered_creation(execution, claim, cancellation);
        }
        let operation = self
            .reserve_creation_operation()
            .map_err(|()| Denial::Busy)?;
        let capacity = self
            .state
            .publication_capacity
            .reserve()
            .map_err(|_| Denial::Busy)?;
        let update = self.state.recovery.take_record_for_update(handle)?;
        let mut custody = update.reactivate_creation(operation, capacity)?;
        custody.begin_owner_execution();
        self.drive_durable_creation(execution, custody, cancellation)
            .map_err(|_| Denial::ReopenRequired)
    }

    fn admit_retained_branch_source(
        &self,
        source: &ProductBranchObservation,
    ) -> Result<crate::branch::RetainedProductBranchCreationSource, RuntimeWorldBranchAdmissionDenial>
    {
        self.admit_retained_creation_source(source)
    }

    fn retire_product_branch_with_request(
        &self,
        observed: &ProductBranchObservation,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<ProductBranchRetirementReport, RuntimeWorldBranchRetirementDenial> {
        self.retire_observed_branch(observed, execution)
    }
}

pub(super) fn admit_branch_gesture(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<(), worth_execution::WorkCeilingDenial> {
    let (admission, _) = execution.run_native_with_checkpoint(|context| {
        if context.has_accounting() {
            context.checkpoint(1)
        } else {
            context.poll()
        }
    })?;
    admission.map_err(worth_execution::WorkCeilingDenial::Stopped)
}
