//! Rebind inline Source projections without reading region data.
use super::*;
use worth_relational::facade::runtime::{
    AdmittedManagedIndexCheckpoint, ManagedIndexCheckpointInlineRow, ManagedIndexSourceRebuild,
};

impl PersistentSourceRows {
    pub(in super::super) fn checkpoint_inline_rows(
        &self,
    ) -> Option<Vec<ManagedIndexCheckpointInlineRow>> {
        if !self.program.projection_routes().is_empty() {
            return None;
        }
        self.entries
            .iter()
            .map(|(entity, entry)| {
                let [row] = entry.row.raw_rows() else {
                    return None;
                };
                let fields = row
                    .fields()
                    .iter()
                    .map(|field| {
                        if field.content().is_some() {
                            return None;
                        }
                        Some((field.result_path().to_owned(), field.value().clone()))
                    })
                    .collect::<Option<_>>()?;
                Some(ManagedIndexCheckpointInlineRow {
                    entity: *entity,
                    fields,
                })
            })
            .collect()
    }

    pub(in super::super::super) fn readmit_inline_rows(
        execution: &ExecutionRequest<'_, '_>,
        loan: &ManagedIndexSourceRebuild,
        admitted: &AdmittedManagedIndexCheckpoint,
        owner: WorthQueryGraphWorkSessionIdentity,
        graph: &WorthQueryInstalledGraphReadContract,
        maximum: usize,
    ) -> Result<Option<Self>, MaterialDenial> {
        let Some(values) = &admitted.artifact().contents.inline_rows else {
            return Ok(None);
        };
        if values.len() > maximum {
            return Err(ManagedIndexSourcePreparationDenial::Source(
                DerivedRelationReadDenial::Definition(DerivedRelationDenial::WorkBudgetExceeded),
            )
            .into());
        }
        let Some(occurrences) = loan.checkpoint_occurrences(*execution, admitted)? else {
            return Ok(None);
        };
        let mut entries = ExecutionOrderedMap::default();
        let mut dependencies = OccurrencePostings::default();
        for (occurrence, values) in occurrences.into_iter().zip(values) {
            let entity = occurrence.entity();
            let entry =
                Entry::readmit_inline(execution, loan.program(), graph, occurrence, values)?;
            dependencies
                .insert_entry(
                    entity,
                    entry.dependencies.iter().map(ViewDependency::entity),
                    execution,
                )
                .map_err(|cause| ordered_denial(execution, cause))?;
            entries
                .insert_cloned_native_for_request(&entity, &entry.into_arc(execution)?, *execution)
                .map_err(|cause| ordered_denial(execution, cause))?;
        }
        Ok(Some(Self {
            owner,
            program: loan.program().clone(),
            scope: loan.scope(),
            entries,
            dependencies,
        }))
    }
}
