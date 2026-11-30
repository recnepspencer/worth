//! An admitted Parent names the Source scope whose index this request folds.
use super::super::{
    index_fold::{
        AdmittedOrderedIndexFold, IndexRows, WorthQueryManagedIndexFold,
        WorthQueryManagedIndexRangeFold,
    },
    maintained_read,
};
use super::*;
use crate::domain_computation::primary_graph::application_query::{
    output_source_observation::SourceQueryReaderAccess, ApplicationQueryNativeAccess,
};
use std::ops::RangeBounds;
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;

impl<S: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<S> {
    /// Folds every row of the maintained Source of `I` in the Parent's scope.
    /// Parent admission and a fresh Source READ precede the fold.
    pub fn fold_application_managed_index<B, I>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        binding: &WorthQueryInstalledApplicationQueryBinding<S, B>,
        external: &WorthQueryAuthenticatedExternalPrincipal<S>,
        plan: BoundPlan<'_, S, B>,
    ) -> Result<AdmittedOrderedIndexFold<I::Summary>, Denial>
    where
        B: ApplicationQueryBinding<S>,
        I: WorthQueryManagedIndexFold<S>,
    {
        self.fold_admitted_parent::<B, I>(phase, binding, external, plan, &IndexRows::all())
    }

    /// As [`Self::fold_application_managed_index`], for the rows between two keys.
    pub fn fold_application_managed_index_range<B, I>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        binding: &WorthQueryInstalledApplicationQueryBinding<S, B>,
        external: &WorthQueryAuthenticatedExternalPrincipal<S>,
        plan: BoundPlan<'_, S, B>,
        keys: impl RangeBounds<I::Key>,
    ) -> Result<AdmittedOrderedIndexFold<I::Summary>, Denial>
    where
        B: ApplicationQueryBinding<S>,
        I: WorthQueryManagedIndexRangeFold<S>,
    {
        self.fold_admitted_parent::<B, I>(
            phase,
            binding,
            external,
            plan,
            &IndexRows::between(&keys),
        )
    }

    fn fold_admitted_parent<B, I>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        binding: &WorthQueryInstalledApplicationQueryBinding<S, B>,
        external: &WorthQueryAuthenticatedExternalPrincipal<S>,
        mut plan: BoundPlan<'_, S, B>,
        rows: &IndexRows<'_, S, I>,
    ) -> Result<AdmittedOrderedIndexFold<I::Summary>, Denial>
    where
        B: ApplicationQueryBinding<S>,
        I: WorthQueryManagedIndexFold<S>,
    {
        use super::super::denial::managed_index_denial;
        let execution = phase
            .execution_request_for(&self.runtime.product_runtime)
            .map_err(|_| {
                managed_index_denial(ReceiverCause::Refused(Refusal::ForeignPhase), None)
            })?;
        let allocation = SourceFactsAllocation::open(&execution)
            .map_err(|cause| managed_index_denial(ReceiverCause::Execution(cause), None))?;
        self.fold_parent_source::<B, I>(&execution, binding, external, &mut plan, rows, &allocation)
            .map_err(|cause| managed_index_denial(cause, Some(allocation)))
    }

    fn fold_parent_source<B, I>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        binding: &WorthQueryInstalledApplicationQueryBinding<S, B>,
        external: &WorthQueryAuthenticatedExternalPrincipal<S>,
        plan: &mut BoundPlan<'_, S, B>,
        rows: &IndexRows<'_, S, I>,
        allocation: &Arc<SourceFactsAllocation>,
    ) -> Result<AdmittedOrderedIndexFold<I::Summary>, ReceiverCause>
    where
        B: ApplicationQueryBinding<S>,
        I: WorthQueryManagedIndexFold<S>,
    {
        let context = context::prepare(execution, self, binding, plan, allocation)?;
        let adapter = self
            .managed_indexes
            .get_admitted::<I>(execution, allocation)?
            .ok_or(ReceiverCause::Refused(Refusal::MissingProvider))?;
        if !adapter.installed().admits_association(&context.association) {
            return Err(ReceiverCause::Refused(Refusal::ForeignAssociation));
        }
        let graph = self
            .runtime
            .primary_graph()
            .ok_or(ReceiverCause::Refused(Refusal::ForeignContext))?;
        // Only Native maintenance keeps a checked root current with its Source.
        if graph.layout_ref().managed_source(I::NAME).is_none() {
            return Err(ReceiverCause::Refused(Refusal::UnsupportedMode));
        }
        let shared = context
            .selected
            .retain_selection(execution)?
            .prepare_shared_query_basis()
            .map_err(|(_, cause)| {
                ReceiverCause::Provider(ProviderExecutionDenial::NativeAdmission(cause))
            })?;
        let request = plan.controls.request_scope();
        let access = SourceQueryReaderAccess::ordinary(self, &shared, external, request);
        maintained_read::fold::fold::<S, I>(
            execution,
            self,
            &access,
            &plan.graph_work,
            request,
            &context.association,
            &context.selector,
            &adapter,
            &plan.parameters,
            rows,
            allocation,
            &mut ApplicationQueryNativeAccess::acquire(),
        )
        .map(|folded| folded.fold)
        .map_err(ReceiverCause::Provider)
    }
}
