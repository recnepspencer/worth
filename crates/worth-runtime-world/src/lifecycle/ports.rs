use worth_signal::facade::{SignalError, SignalTransaction};

#[cfg(test)]
use crate::branch::ProductBranchReferenceCell;
use crate::branch::{
    ProductBranchCreationIntent, ProductBranchObservation, ProductBranchRetirementReport,
    RuntimeWorldBootstrapIntent, RuntimeWorldBootstrapOutcome, RuntimeWorldBranchAdmissionDenial,
    RuntimeWorldBranchRetirementDenial, RuntimeWorldReferenceDenial,
};
use crate::identity::ProductBranchIdentity;
use crate::lifecycle::RuntimeWorldInstant;
#[cfg(test)]
use crate::publication::{
    CompositeLateCancellationPosture, CompositePublicationReady, RuntimeWorldPublicationOutcome,
};
use crate::publication::{
    CompositePublicationIntent, CompositePublicationStage, NoEffectCompositePublication,
    OwnerExecutionOutcome, PreparedCompositePublicationWithSignal,
    PreparedCompositePublicationWithoutSignal, ReservedBranchCreationAttempt,
    RuntimeWorldCancellationToken,
};
use crate::recovery::{ProductUnpublishedOwnerEffects, RecoveryContinuationContract};

use super::close::{RuntimeWorldCloseDenial, RuntimeWorldCloseReport};

/// Lifecycle state of the managed Runtime World owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeWorldOwnerLifecycleObservation {
    Open,
    Closing,
    Closed,
}

/// Typed post-close failure for weak Runtime World ports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuntimeWorldOwnerUnavailable {
    _private: (),
}

impl RuntimeWorldOwnerUnavailable {
    pub(crate) const fn new() -> Self {
        Self { _private: () }
    }
}

#[path = "ports/branch_creation.rs"]
mod branch_creation;
pub(crate) use branch_creation::RuntimeWorldBranchCreationRequest;
pub use branch_creation::{
    RuntimeWorldBranchCreationCompletion, RuntimeWorldBranchCreationNoEffect,
    RuntimeWorldBranchCreationRelease, RuntimeWorldHomeBranchCreationRequest,
};

/// Terminal owned by the branch-creation service. A performed value is a new
/// product reference occurrence; a partial value keeps the original custody
/// and any actual owner work in the bounded recovery authority.
#[derive(Debug)]
pub enum RuntimeWorldBranchCreationOutcome {
    NoEffect(RuntimeWorldBranchCreationNoEffect),
    ReleasedOriginal(RuntimeWorldBranchCreationRelease),
    Performed(ProductBranchObservation),
    ProductUnpublished(ProductUnpublishedOwnerEffects),
}

pub(crate) trait RuntimeWorldObservationService:
    super::availability::RuntimeWorldAvailability
{
    fn observe_memory_original_publication(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        effect: worth_relational::facade::durability::ObservedRelationalMemoryCommit,
    ) -> Result<
        crate::history::WorldObservedMemoryPublication,
        crate::history::WorldReadmittedPublicationDenial,
    >;
    fn observe_home_original_publication(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        effect: worth_relational::facade::durability::ReadmittedRelationalAssociatedEffect,
    ) -> Result<
        crate::history::WorldObservedHomePublication,
        crate::history::WorldReadmittedPublicationDenial,
    >;
    fn observe_home_original_publication_with_before_component(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        effect: worth_relational::facade::durability::ReadmittedRelationalAssociatedEffect,
    ) -> Result<
        crate::history::WorldObservedHomePublication,
        crate::history::WorldReadmittedPublicationDenial,
    >;
    fn readmitted_native_publication(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        effect: worth_relational::facade::durability::ReadmittedRelationalAssociatedEffect,
    ) -> Result<
        crate::history::WorldReadmittedPublication,
        crate::history::WorldReadmittedPublicationDenial,
    >;
    fn readmitted_publication(
        &self,
        identity: &worth_foundational::facade::DurableCompositeCommitIdentity,
    ) -> Result<
        crate::history::WorldReadmittedPublication,
        crate::history::WorldReadmittedPublicationDenial,
    >;
    fn product_branch_writers_are_locked_out_for_test(
        &self,
        expected: &ProductBranchObservation,
    ) -> Result<bool, RuntimeWorldBranchAdmissionDenial>;

    fn readmit_product_branch_reference(
        &self,
        description: &crate::branch::ProductBranchReferenceDescription,
    ) -> Result<ProductBranchObservation, crate::branch::ProductBranchReferenceReadmissionDenial>;

    fn admit_product_branch_currentness<'selected>(
        &self,
        expected: &'selected ProductBranchObservation,
    ) -> Result<
        crate::branch::ProductBranchCurrentnessScope<'selected>,
        RuntimeWorldBranchAdmissionDenial,
    >;

    fn installed_product_branches(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<crate::branch::InstalledProductBranches, crate::branch::ProductBranchInventoryDenial>;

    fn observe_installed_product_branches(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<crate::branch::ObservedProductBranches, crate::branch::ProductBranchInventoryDenial>;

    fn observe_product_branch(
        &self,
        branch: &ProductBranchIdentity,
    ) -> Result<ProductBranchObservation, RuntimeWorldBranchAdmissionDenial>;

    fn observe_root_product_branch(
        &self,
    ) -> Result<ProductBranchObservation, RuntimeWorldBranchAdmissionDenial>;
    fn observe_product_branch_occurrence(
        &self,
        occurrence: crate::identity::ProductBranchIncarnation,
    ) -> Result<ProductBranchObservation, RuntimeWorldBranchAdmissionDenial>;

    fn select_product_branch_ancestor(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        target: &ProductBranchObservation,
        source: &crate::identity::CompositeCommitIdentity,
        maximum: Option<std::num::NonZeroUsize>,
    ) -> Result<
        crate::branch::ProductBranchAncestorSelection,
        crate::branch::ProductBranchAncestorSelectionDenial,
    >;

    fn select_retained_product_branch_ancestor(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        target: &ProductBranchObservation,
        source: &crate::identity::CompositeCommitIdentity,
        maximum: Option<std::num::NonZeroUsize>,
    ) -> Result<
        crate::branch::ProductBranchAncestorSelection,
        crate::branch::ProductBranchAncestorSelectionDenial,
    >;

    fn open_exact_product_history(
        &self,
        execution: worth_execution::ExecutionRequest<'_, '_>,
        target: &ProductBranchObservation,
    ) -> Result<crate::branch::ProductExactHistoryCursor, crate::branch::ProductExactHistoryDenial>;

    fn prepare_exact_product_history_page<'request, 'authority>(
        &self,
        execution: worth_execution::ExecutionRequest<'request, 'authority>,
        cursor: &crate::branch::ProductExactHistoryCursor,
    ) -> Result<
        crate::branch::PreparedProductExactHistoryPage<'request, 'authority>,
        crate::branch::ProductExactHistoryDenial,
    >;

    fn prepare_retained_product_history_page<'request, 'authority>(
        &self,
        execution: worth_execution::ExecutionRequest<'request, 'authority>,
        cursor: &crate::branch::ProductExactHistoryCursor,
    ) -> Result<
        crate::branch::PreparedProductExactHistoryPage<'request, 'authority>,
        crate::branch::ProductExactHistoryDenial,
    >;

    fn trace_product_branch_ancestry(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        occurrence: crate::identity::ProductBranchIncarnation,
        maximum: Option<std::num::NonZeroUsize>,
    ) -> Result<crate::branch::ProductBranchHistoryTraversal, RuntimeWorldBranchAdmissionDenial>;

    fn continue_product_branch_ancestry(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        previous: &crate::branch::ProductBranchHistoryTraversal,
        maximum: Option<std::num::NonZeroUsize>,
    ) -> Result<crate::branch::ProductBranchHistoryTraversal, RuntimeWorldBranchAdmissionDenial>;

    fn observe_product_branch_history_entry(
        &self,
        history: &crate::branch::ProductBranchHistoryTraversal,
        index: usize,
    ) -> Result<ProductBranchObservation, RuntimeWorldBranchAdmissionDenial>;
}

/// Shared internal seam for product-reference creation and retirement. The
/// per-owner creation plans live in `ProductBranchCreationIntent`; retirement
/// reports the component work it did not perform instead of silently
/// deleting a component branch.
pub(crate) trait RuntimeWorldBranchService:
    super::availability::RuntimeWorldAvailability
{
    fn root_product_occurrence(&self) -> Option<crate::identity::ProductBranchIncarnation>;
    fn check_out_branch(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        occurrence: crate::identity::ProductBranchIncarnation,
    ) -> Result<crate::branch::ProductBranchCheckout, crate::branch::ProductBranchCheckoutDenial>;
    fn archive_branch(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        occurrence: crate::identity::ProductBranchIncarnation,
    ) -> Result<
        crate::branch::ProductBranchReferenceSnapshot,
        crate::branch::RuntimeWorldBranchArchiveDenial,
    >;
    fn install_reference_move_authority(
        &self,
        authority: worth_proof::InstalledReferenceMoveAuthority,
    ) -> bool;
    fn reference_move_scope(
        &self,
        target: &ProductBranchObservation,
        authority: &ProductBranchObservation,
        kind: worth_proof::ReferenceMoveKind,
    ) -> Result<worth_proof::ReferenceMoveScope, RuntimeWorldReferenceDenial>;
    fn admit_reference_move(
        &self,
        target: ProductBranchObservation,
        admitted: &worth_proof::AdmittedReferenceMove,
    ) -> Result<ProductBranchObservation, RuntimeWorldReferenceDenial>;
    fn branch_protection(
        &self,
        occurrence: crate::identity::ProductBranchIncarnation,
    ) -> Result<crate::branch::BranchProtectionState, RuntimeWorldReferenceDenial>;
    fn frontier_tag(
        &self,
        occurrence: crate::identity::ProductBranchIncarnation,
    ) -> Result<Option<crate::branch::FrontierTag>, RuntimeWorldReferenceDenial>;
    fn set_branch_protection(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        target: &ProductBranchObservation,
        rules: crate::branch::BranchProtection,
    ) -> Result<crate::branch::BranchProtectionState, RuntimeWorldReferenceDenial>;
    fn tag_reference(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        sealed: &ProductBranchObservation,
        tagged: &ProductBranchObservation,
        pin: crate::retention::frontier_pin::PinId,
        manifest: &crate::retention::frontier_pin::HomeRootManifest,
    ) -> Result<crate::branch::FrontierTag, RuntimeWorldReferenceDenial>;
    fn merge_bases(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        target: &ProductBranchObservation,
        source: &ProductBranchObservation,
        budget: std::num::NonZeroUsize,
    ) -> Result<crate::history::RetainedMergeBases, crate::history::CompositeMergeBaseDenial>;
    fn exclusive_range(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        head: &ProductBranchObservation,
        below: &crate::history::CompositeRuntimeWorldCommit,
        budget: std::num::NonZeroUsize,
    ) -> Result<crate::history::RetainedCommitRange, crate::history::CompositeMergeBaseDenial>;
    fn fast_forward_relation(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        target: &ProductBranchObservation,
        source: &ProductBranchObservation,
        budget: Option<std::num::NonZeroUsize>,
    ) -> Result<crate::history::RetainedFastForward, crate::history::CompositeMergeBaseDenial>;
    fn observe_archived_branch(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        occurrence: crate::identity::ProductBranchIncarnation,
    ) -> Result<ProductBranchObservation, crate::branch::RuntimeWorldBranchArchiveDenial>;
    fn adopt_product_root(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        expected: &ProductBranchObservation,
        candidate: &ProductBranchObservation,
    ) -> Result<(), super::ProductRootAdoptionDenial>;

    fn with_home_program_binding(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        expected: &ProductBranchObservation,
        required: &worth_proof::HomeProgramTransitionRequired,
        successor: &worth_proof::AdmittedHomeProgramTransitionSuccessor<
            &worth_foundational::facade::ApplicationHomeBinding,
        >,
        handoff: &mut dyn for<'owner> FnMut(super::PreparedWorldHomeProgramBinding<'owner>),
    ) -> Result<(), super::WorldHomeProgramBindingDenial>;

    fn admit_retained_branch_source(
        &self,
        source: &ProductBranchObservation,
    ) -> Result<crate::branch::RetainedProductBranchCreationSource, RuntimeWorldBranchAdmissionDenial>;
    fn reserve_creation_name_ordinal(&self) -> Result<u64, RuntimeWorldBranchAdmissionDenial>;

    fn create_product_branch(
        &self,
        request: RuntimeWorldBranchCreationRequest<'_, '_, '_>,
    ) -> Result<RuntimeWorldBranchCreationOutcome, RuntimeWorldBranchAdmissionDenial>;

    fn resume_creation(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        handle: &crate::recovery::ProductUnpublishedRecoveryHandle,
        cancellation: &RuntimeWorldCancellationToken,
    ) -> Result<RuntimeWorldBranchCreationOutcome, crate::recovery::RuntimeWorldRecoveryDenial>;

    /// Retire the installed occurrence proved by this observation. Later head
    /// movement is allowed; a recreated name is a different occurrence.

    /// Retire the installed occurrence under the caller's active execution request.
    fn retire_product_branch_with_request(
        &self,
        observed: &ProductBranchObservation,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<ProductBranchRetirementReport, RuntimeWorldBranchRetirementDenial>;
}

/// Shared internal seam for the serial owner execution pipeline. Preparation
/// lowers and reserves in one step, so no caller can hold a lowered plan
/// without the bounded capacities that authorize executing it.
pub(crate) trait RuntimeWorldPreparationService {
    /// The prepared type is chosen by the intent's compile-visible stage: a
    /// `WithoutSignal` intent cannot yield a Signal-advancing reservation.
    fn prepare_publication<S>(
        &self,
        expected: ProductBranchObservation,
        intent: CompositePublicationIntent<S>,
        cancellation: &RuntimeWorldCancellationToken,
        deadline: Option<RuntimeWorldInstant>,
    ) -> Result<S::Prepared, NoEffectCompositePublication>
    where
        S: CompositePublicationStage;

    fn prepare_creation(
        &self,
        source: ProductBranchObservation,
        intent: ProductBranchCreationIntent,
        cancellation: &RuntimeWorldCancellationToken,
        deadline: Option<RuntimeWorldInstant>,
    ) -> Result<ReservedBranchCreationAttempt, RuntimeWorldBranchAdmissionDenial>;
}

#[path = "ports/owner_execution.rs"]
mod owner_execution;
pub(crate) use owner_execution::RuntimeWorldOwnerExecutionService;

#[cfg(test)]
pub(crate) trait RuntimeWorldProductPublicationService {
    fn publish(
        &self,
        ready: CompositePublicationReady,
        cell: &ProductBranchReferenceCell,
        late_cancellation: CompositeLateCancellationPosture,
    ) -> RuntimeWorldPublicationOutcome;
}

mod recovery;
pub(crate) use recovery::RuntimeWorldRecoveryService;

/// Shared internal seam for one-shot root bootstrap and owner close. Close
/// reports what it drained and what it deliberately left to the component
/// owners rather than returning a bare unit.
pub(crate) trait RuntimeWorldLifecycleService:
    super::availability::RuntimeWorldAvailability
{
    fn bootstrap_root(&self, intent: RuntimeWorldBootstrapIntent) -> RuntimeWorldBootstrapOutcome;

    fn close(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<RuntimeWorldCloseReport, RuntimeWorldCloseDenial>;
}
