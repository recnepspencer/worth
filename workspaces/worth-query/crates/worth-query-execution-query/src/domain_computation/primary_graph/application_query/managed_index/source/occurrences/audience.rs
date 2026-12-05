//! Reacquire only reachable occurrences on the selected Native Source loan.
use super::*;
use crate::domain_computation::primary_graph::application_query::row_audience::RowAudience;
use crate::domain_computation::provider_session::WorthQueryObservedGraphReadWork;

impl PersistentSourceRows {
    pub(in crate::domain_computation::primary_graph::application_query::managed_index) fn acquire_audience(
        execution: &ExecutionRequest<'_, '_>,
        rows: &ManagedIndexSourceRows<'_>,
        owner: WorthQueryGraphWorkSessionIdentity,
        graph: &WorthQueryInstalledGraphReadContract,
        maximum: usize,
        audience: &RowAudience,
    ) -> Result<(Self, WorthQueryObservedGraphReadWork), MaterialDenial> {
        let mut entries = ExecutionOrderedMap::default();
        let mut work = super::super::read_work::SourceProjectionWork::default();
        let dependencies = OccurrencePostings::default();
        for entity in audience.roots() {
            let Some(member) = rows.prepare_occurrence(entity)? else {
                continue;
            };
            if entries.len() >= maximum {
                return Err(DerivedRelationReadDenial::Definition(
                    DerivedRelationDenial::WorkBudgetExceeded,
                )
                .into());
            }
            let (entry, observed) = project_observed(
                execution,
                rows.program(),
                rows,
                member.occurrence().clone(),
                graph,
                ProjectionMembership::Inverse(&member),
            )?;
            work.append(observed)?;
            entries
                .insert_cloned_native_for_request(&entity, &entry.into_arc(execution)?, *execution)
                .map_err(|cause| ordered_denial(execution, cause))?;
        }
        let observed = work.complete(entries.len());
        Ok((
            Self {
                owner,
                program: rows.program().clone(),
                scope: rows.scope(),
                entries,
                dependencies,
            },
            observed,
        ))
    }
}
