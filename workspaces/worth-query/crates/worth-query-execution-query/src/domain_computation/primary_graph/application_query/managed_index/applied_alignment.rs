//! Select the before-basis fast path only when the applied read is aligned.
use super::execution::ProviderExecutionDenial as Denial;
mod footprint;
use super::receiver::BoundPlan;
use crate::domain_computation::primary_graph::{
    application_attempt::AppliedSourceAlignment, application_query::SourceQueryReaderAccess,
    source_facts::SourceFactsAllocation, WorthQueryPrimaryGraphApplicationRuntime,
};
use footprint::parent_footprint;
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_query_installation::facade::{ApplicationSchema, WorthQueryInstalledManagedIndexParent};
use worth_relational::facade::{
    identity::EntityId,
    mvcc::{ManagedIndexParentReadFootprint, RelationalAuthoredCoupledCandidate},
    runtime::{RelationalAppliedCandidateReadIdentity, RelationalPinnedRead},
};

/// The issuing assembly and both pins of an applied decision read.
#[derive(Clone, Copy)]
pub struct AppliedManagedIndexRead<'a> {
    pub assembly: &'a RelationalAuthoredCoupledCandidate<'a>,
    /// The coupled owner that marks later appends against an aligned read.
    pub participants:
        &'a dyn crate::domain_computation::primary_graph::provider::AppliedOutputParticipants,
    pub before: &'a RelationalPinnedRead,
    pub candidate: &'a RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
}

/// Before any Native candidate exists, retain the footprint of the prefix's
/// committed read. Publication gives it a post-own image and tracks later appends.
pub(super) fn authored_prefix<S, B>(
    execution: &ExecutionRequest<'_, '_>,
    access: &SourceQueryReaderAccess<'_, S>,
    plan: &BoundPlan<'_, S, B>,
    association: &WorthQueryInstalledManagedIndexParent,
    allocation: &SourceFactsAllocation,
) -> Result<Arc<AppliedSourceAlignment>, Denial>
where
    S: ApplicationSchema,
    B: worth_query_declaration::facade::application_query::ApplicationQueryBinding<S>,
{
    let graph = access
        .application
        .primary_graph()
        .ok_or(Denial::ForeignAssociation)?;
    let footprint = parent_footprint(
        graph.layout_ref(),
        plan.query.read_graph(),
        &worth_query_declaration::facade::application_query::ApplicationQueryBindingReference::of::<
            S,
            B,
        >(),
    )?;
    allocation.claim_arc::<AppliedSourceAlignment>(execution)?;
    Ok(Arc::new(AppliedSourceAlignment::new(
        &association.definition().parts().name,
        plan.scope.entity_id(),
        footprint,
        None,
    )))
}

impl AppliedManagedIndexRead<'_> {
    /// Retain the exact candidate scope whose maintained Source supplied the
    /// probe. Later appends must preserve it before the decision can publish.
    pub(super) fn retain_candidate_read<S, B>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        access: &SourceQueryReaderAccess<'_, S>,
        plan: &BoundPlan<'_, S, B>,
        name: &str,
        allocation: &SourceFactsAllocation,
    ) -> Result<Arc<AppliedSourceAlignment>, Denial>
    where
        S: ApplicationSchema,
        B: worth_query_declaration::facade::application_query::ApplicationQueryBinding<S>,
    {
        let graph = access
            .application
            .primary_graph()
            .ok_or(Denial::ForeignAssociation)?;
        let footprint = parent_footprint(
            graph.layout_ref(), plan.query.read_graph(),
            &worth_query_declaration::facade::application_query::ApplicationQueryBindingReference::of::<S, B>(),
        )?;
        allocation.claim_arc::<AppliedSourceAlignment>(execution)?;
        let alignment = Arc::new(AppliedSourceAlignment::new(
            name,
            plan.scope.entity_id(),
            footprint,
            Some(self.candidate.candidate_identity().clone()),
        ));
        self.participants
            .retain_source_alignment(Arc::clone(&alignment), self.candidate);
        Ok(alignment)
    }

    /// The retained claim when the selected before basis can supply the whole
    /// Parent read: the coupled owner marks every later append that changes
    /// it, so the committed read keeps exact candidate support.
    pub fn aligned<S: ApplicationSchema>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
        association: &WorthQueryInstalledManagedIndexParent,
        scope: EntityId,
        reads: &worth_query_installation::facade::WorthQueryInstalledGraphReadContract,
        parent: &worth_query_declaration::facade::application_query::ApplicationQueryBindingReference,
    ) -> Result<Option<std::sync::Arc<AppliedSourceAlignment>>, Denial> {
        let graph = application
            .primary_graph()
            .ok_or(Denial::ForeignAssociation)?;
        let program = graph
            .layout_ref()
            .managed_source(&association.definition().parts().name)
            .ok_or(Denial::ForeignAssociation)?;
        let footprint = parent_footprint(graph.layout_ref(), reads, parent)?;
        if !self
            .assembly
            .managed_source_unchanged_at(execution, program, self.candidate, scope, &footprint)
            .map_err(Denial::NativeSource)?
        {
            return Ok(None);
        }
        crate::domain_computation::primary_graph::source_facts::SourceFactsAllocation::work(
            execution, 1,
        )?;
        let alignment = std::sync::Arc::new(AppliedSourceAlignment::new(
            &association.definition().parts().name,
            scope,
            footprint,
            Some(self.candidate.candidate_identity().clone()),
        ));
        self.participants
            .retain_source_alignment(std::sync::Arc::clone(&alignment), self.candidate);
        Ok(Some(alignment))
    }
}
