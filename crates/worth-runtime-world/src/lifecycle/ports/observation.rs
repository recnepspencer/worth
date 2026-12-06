use super::*;
use crate::identity::ProductBranchIncarnation;

pub(crate) trait RuntimeWorldObservationService:
    crate::lifecycle::availability::RuntimeWorldAvailability
{
    fn continues_workspace_publication(
        &self,
        receiver: ProductBranchIncarnation,
        source: ProductBranchIncarnation,
        source_generation: u64,
    ) -> bool;

    fn observe_original_publication_ancestor(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        receiver: &crate::branch::ProductBranchObservation,
        original: &worth_foundational::facade::RecordedProductBranchReference,
        maximum: Option<std::num::NonZeroUsize>,
    ) -> Result<
        crate::branch::ProductBranchObservation,
        crate::branch::ProductBranchAncestorSelectionDenial,
    >;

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
