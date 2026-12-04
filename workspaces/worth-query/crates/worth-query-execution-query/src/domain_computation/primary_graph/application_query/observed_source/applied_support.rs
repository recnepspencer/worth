//! Actual discovery dependencies remain tied to the candidate that read them.
use super::*;
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationObservedFact as Fact, WorthQueryPrimaryGraphApplicationRuntime,
};
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_query_execution_lineage::facade::ports::SourceExpectationDenialInternalPort as _;
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial;
use worth_relational::facade::{
    runtime::{RelationalAppliedCandidateReadIdentity, RelationalPinnedRead, RelationalRuntime},
    snapshots::SnapshotHandle,
};

pub struct AppliedQuerySupport {
    query: String,
    pin: RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
    facts: Vec<Fact>,
    managed: Option<
        std::sync::Arc<super::super::managed_index::applied_read::AppliedManagedSourceSupport>,
    >,
}
impl<Q, V> AppliedQuerySource<Q, V> {
    pub fn retain_candidate_support<S: worth_query_installation::facade::ApplicationSchema>(
        &self,
        application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        request: &worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
        query: &str,
        pin: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
    ) -> Result<AppliedQuerySupport, WorthQuerySourceExpectationDenial> {
        let foreign = || {
            WorthQuerySourceExpectationDenial::from_kind_and_subject(
                WorthQuerySourceExpectationDenialKind::SourceContractMismatch,
                query,
            )
        };
        let graph = application.runtime.primary_graph().ok_or_else(foreign)?;
        if self.runtime_authority != application.runtime.authority_identity().as_u64()
            || self.candidate.qualification() != pin.candidate_identity().qualification()
        {
            return Err(foreign());
        }
        let facts = fact_conversion::applied_facts(
            self.meaning.footprint(),
            graph.layout_ref(),
            query,
            fact_conversion::SourceFactExpansionControl::in_request(*execution, Some(request)),
        )?;
        Ok(AppliedQuerySupport {
            query: query.into(),
            pin: pin.clone(),
            facts,
            managed: self.managed.clone(),
        })
    }
}
impl AppliedQuerySupport {
    /// Discovery owns the complete result set as well as every projected row.
    pub(super) fn from_discovery(
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        request: &worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
        layout: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphLayout,
        query: &str,
        pin: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
        selection: WorthQueryObservedSourceFootprint,
        rows: Vec<WorthQueryObservedSourceFootprint>,
    ) -> Result<Self, WorthQuerySourceExpectationDenial> {
        use crate::domain_computation::primary_graph::source_facts::SourceFactsAllocation;
        let memory = || {
            WorthQuerySourceExpectationDenial::from_kind_and_subject(
                WorthQuerySourceExpectationDenialKind::PreparationMemoryExceeded,
                query,
            )
        };
        let allocation = SourceFactsAllocation::open(execution).map_err(|_| memory())?;
        let control =
            fact_conversion::SourceFactExpansionControl::in_request(*execution, Some(request));
        let mut facts = Vec::new();
        for footprint in std::iter::once(selection).chain(rows.into_iter().map(|mut row| {
            // The result set already retains the full traversal, including
            // filtered and empty frontiers, once for the whole discovery.
            row.root_selection = None;
            row
        })) {
            let projected = fact_conversion::applied_facts(&footprint, layout, query, control)?;
            let needed = facts
                .len()
                .checked_add(projected.len())
                .ok_or_else(memory)?;
            if needed > facts.capacity() {
                let target = needed.max(facts.capacity().saturating_mul(2));
                allocation
                    .claim_slice::<Fact>(execution, target - facts.capacity())
                    .map_err(|_| memory())?;
                facts
                    .try_reserve_exact(target - facts.len())
                    .map_err(|_| memory())?;
            }
            facts.extend(projected);
        }
        let facts = fact_conversion::materialization::merge_facts(facts, control, query)?;
        Ok(Self {
            query: query.into(),
            pin: pin.clone(),
            facts,
            managed: None,
        })
    }

    pub fn query(&self) -> &str {
        &self.query
    }
    /// The candidate image this support observed.
    pub fn pin(&self) -> &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity> {
        &self.pin
    }
    pub fn changed_fact(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &RelationalRuntime,
        before: &SnapshotHandle,
        earlier: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
        image: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
    ) -> Result<Option<&Fact>, WorthQueryApplicationAttemptDenial> {
        if let Some(managed) = &self.managed
            && let Some(fact) = managed.changed_fact(execution, runtime, before, earlier, image)?
        {
            return Ok(Some(fact));
        }
        for fact in &self.facts {
            if !fact.support_equal_after_own_effect(execution, runtime, before, earlier, image)? {
                return Ok(Some(fact));
            }
        }
        Ok(None)
    }
}
