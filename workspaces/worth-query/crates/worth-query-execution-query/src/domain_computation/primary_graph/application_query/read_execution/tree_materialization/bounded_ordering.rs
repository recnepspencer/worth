//! Query admits ordering influence and translates typed boundaries.
use super::{
    projection_denial, ResultTreeRead, ResultTreeWork, WorthQueryApplicationProjectionNode,
    WorthQueryApplicationReadExecutionDenial as Denial,
};
use crate::domain_computation::primary_graph::{
    application_query::{
        disclosure::WorthQueryApplicationQueryGovernance, read_execution::native_query,
    },
    WorthQueryPrimaryGraphLayout,
};
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_query::{
    ApplicationQueryObservableInfluence, ApplicationQueryOrderingDirection,
};
use worth_query_installation::facade::{
    WorthQueryInstalledGraphOrdering, WorthQueryInstalledGraphReadContract,
};
use worth_relational::facade::{
    identity::{EntityId, KindId},
    runtime::{
        QueryCollectionOrdering, QueryCollectionScope, QueryOrderDirection, QueryOrderField,
        QueryPageWindow, QueryRowPredicate, RelationalQueryPlan, RelationalQueryPlanResult,
    },
};

pub(super) struct AdmittedOrdering<'a> {
    terms: Vec<&'a WorthQueryInstalledGraphOrdering>,
    fields: Vec<QueryOrderField>,
    kind: KindId,
    subject: &'a str,
}

impl<'a> AdmittedOrdering<'a> {
    pub fn new(
        graph: &WorthQueryPrimaryGraphLayout,
        contract: &'a WorthQueryInstalledGraphReadContract,
        governance: &WorthQueryApplicationQueryGovernance,
        subject: &'a str,
        entity_name: &str,
    ) -> Result<Self, Denial> {
        let mut terms = Vec::new();
        let mut fields = Vec::new();
        for term in contract
            .ordering()
            .iter()
            .filter(|term| term.collection_path() == subject)
        {
            governance
                .admit_internal_projection(
                    term.field(),
                    term.field_key(),
                    ApplicationQueryObservableInfluence::Ordering,
                )
                .ok_or_else(|| projection_denial(term.result_path()))?;
            terms.push(term);
            fields.push(QueryOrderField {
                field: native_query::field(
                    term.aspect_key(),
                    term.field_key(),
                    term.scalar_family(),
                    false,
                ),
                direction: match term.direction() {
                    ApplicationQueryOrderingDirection::Ascending => QueryOrderDirection::Ascending,
                    ApplicationQueryOrderingDirection::Descending => {
                        QueryOrderDirection::Descending
                    }
                },
            });
        }
        let kind = graph
            .entity_kind(entity_name)
            .ok_or_else(|| projection_denial(entity_name))?;
        Ok(Self {
            terms,
            fields,
            kind,
            subject,
        })
    }

    pub fn terms(&self) -> &[&WorthQueryInstalledGraphOrdering] {
        &self.terms
    }

    pub fn execute(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        read: &ResultTreeRead<'_>,
        candidates: &[EntityId],
        window: Option<QueryPageWindow<'_>>,
        work: &mut ResultTreeWork,
    ) -> Result<RelationalQueryPlanResult, Denial> {
        let scope = QueryCollectionScope {
            candidates,
            kind: self.kind,
            predicate: QueryRowPredicate::default(),
            related: &[],
        };
        let result = native_query::execute(
            self.subject,
            |admit_work| {
                read.execute_collection(
                    execution,
                    RelationalQueryPlan {
                        scope,
                        ordering: Some(QueryCollectionOrdering {
                            fields: &self.fields,
                        }),
                        window,
                        admit_work: Some(admit_work),
                    },
                )
            },
            |units| work.charge_traversal_work(units as u64, self.subject),
        )?;
        work.reads.record_fields(result.field_reads);
        work.ordering_comparisons = work
            .ordering_comparisons
            .saturating_add(result.ordering_comparisons);
        Ok(result)
    }

    /// Apply Native's occurrence permutation to the already typed tree.
    pub fn order_rows(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        read: &ResultTreeRead<'_>,
        rows: &mut [WorthQueryApplicationProjectionNode],
        work: &mut ResultTreeWork,
    ) -> Result<(), Denial> {
        if self.terms.is_empty() || rows.len() < 2 {
            return Ok(());
        }
        let bytes = (rows.len() * (size_of::<EntityId>() + size_of::<usize>())) as u64;
        let _scratch = execution
            .reserve_retained_memory(bytes)
            .map_err(|cause| super::super::relational_read_denial(cause.into(), self.subject))?;
        let mut candidates = super::allocate_result_vector(rows.len(), self.subject)?;
        candidates.extend(
            rows.iter()
                .map(WorthQueryApplicationProjectionNode::entity_id),
        );
        let ordered = self.execute(execution, read, &candidates, None, work)?;
        let mut destinations = super::allocate_result_vector(rows.len(), self.subject)?;
        destinations.resize(rows.len(), 0);
        for (destination, source) in ordered.positions().enumerate() {
            work.charge_traversal_work(1, self.subject)?;
            destinations[source] = destination;
        }
        for position in 0..rows.len() {
            while destinations[position] != position {
                work.charge_traversal_work(1, self.subject)?;
                let destination = destinations[position];
                rows.swap(position, destination);
                destinations.swap(position, destination);
            }
        }
        Ok(())
    }
}
