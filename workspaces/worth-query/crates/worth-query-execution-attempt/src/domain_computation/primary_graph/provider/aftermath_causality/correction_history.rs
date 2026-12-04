//! Exact lineage postings and consumption reads; never whole-history reconstruction.
use super::*;
use crate::domain_computation::application_aftermath::WorthQueryRecordedCorrectionSource;
use worth_foundational::facade::AspectFieldLocator;
use worth_query_execution_contracts::facade::WorthQueryAftermathCausalityReadDenial;
use worth_relational::facade::indexes::DerivedIndexId;

impl WorthQueryPrimaryGraphProvider {
    pub fn reversal_of_source_at_basis(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        basis: &worth_relational::facade::branch::AdmittedRelationalBranchBasis,
        source: &WorthQueryRecordedCorrectionSource,
    ) -> Result<Option<WorthQueryCanonicalCorrectionFact>, WorthQueryAftermathCausalityReadDenial>
    {
        let layout = self.graph.layout_ref().provider_aftermath_causality();
        self.lookup_correction_fact(
            execution,
            basis,
            layout.lineage.reversed_source_index,
            &layout.lineage.reversed_source,
            lineage_fields::selector(&source.coordinates()),
            source.world_owner_coordinate(),
        )
    }
    fn lookup_correction_fact(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        basis: &worth_relational::facade::branch::AdmittedRelationalBranchBasis,
        index: DerivedIndexId,
        locator: &AspectFieldLocator,
        value: AspectValue,
        owner: worth_foundational::facade::WorldOwnerCoordinate,
    ) -> Result<Option<WorthQueryCanonicalCorrectionFact>, WorthQueryAftermathCausalityReadDenial>
    {
        self.with_correction_snapshot(execution, basis, index, |runtime, snapshot, layout| {
            let request = BoundedEntityFieldLookupRequest::new(
                snapshot.clone(),
                index,
                layout.entity_kind,
                locator.clone(),
                value,
                2,
            )
            .map_err(|_| WorthQueryAftermathCausalityReadDenial::Unavailable)?;
            let rows = runtime
                .index_access()
                .execute_bounded_entity_field_lookup(
                    request,
                    BoundedIndexParityMode::Production,
                    execution,
                )
                .map_err(lookup_denial)?;
            if rows.overflowed() || rows.candidate_entity_ids().len() > 1 {
                return Err(
                    WorthQueryAftermathCausalityReadDenial::InconsistentCanonicalRelationships,
                );
            }
            rows.candidate_entity_ids()
                .first()
                .map(|entity| {
                    canonical_record::read(runtime, snapshot, layout, execution, *entity, owner)
                })
                .transpose()
        })
    }
    pub(super) fn with_correction_snapshot<T>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        basis: &worth_relational::facade::branch::AdmittedRelationalBranchBasis,
        index: DerivedIndexId,
        read: impl FnOnce(
            &worth_relational::facade::runtime::RelationalRuntime,
            &worth_relational::facade::snapshots::SnapshotHandle,
            &WorthQueryAftermathCausalityLayout,
        ) -> Result<T, WorthQueryAftermathCausalityReadDenial>,
    ) -> Result<T, WorthQueryAftermathCausalityReadDenial> {
        self.graph.with_runtime(execution, |runtime| {
            execution.consult().map_err(|cause| aftermath_read_stop(cause.into()))?;
            // Admit an authentic carried/known-empty selection through Native's
            // ordinary field preparation; discarded populations still refuse.
            if !crate::domain_computation::primary_graph::index_currency::selected_index_is_current(
                execution,
                runtime,
                basis,
                index,
            )
            .map_err(aftermath_read_stop)?
            {
                runtime
                    .index_authority()
                    .ensure_field_index_for_basis(
                        index,
                        basis,
                        crate::domain_computation::primary_graph::index_maintenance_budget::ordinary_index_maintenance_budget(),
                        execution,
                    )
                    .map_err(|denial| match denial.kind {
                        worth_relational::facade::indexes::DerivedIndexMaintenanceDenialKind::Execution(
                            cause,
                        ) => aftermath_read_stop(cause),
                        _ => WorthQueryAftermathCausalityReadDenial::IndexUnavailable {
                            index_id: index,
                        },
                    })?;
            }
            let snapshot = crate::domain_computation::primary_graph::exact_basis_access::open_exact_basis_snapshot(runtime, basis).map_err(|denial| aftermath_snapshot_denial(denial.into()))?;
            let result = read(runtime, &snapshot, self.graph.layout_ref().provider_aftermath_causality());
            crate::relational_snapshot_release::release_query_snapshot(runtime, &snapshot);
            result
        })
    }
}

fn lookup_denial(
    denial: worth_relational::facade::indexes::BoundedEntityFieldLookupDenial,
) -> WorthQueryAftermathCausalityReadDenial {
    match denial.kind() {
        worth_relational::facade::indexes::BoundedEntityFieldLookupDenialKind::Execution(cause) => {
            aftermath_read_stop(cause)
        }
        worth_relational::facade::indexes::BoundedEntityFieldLookupDenialKind::IndexNotInstalled
        | worth_relational::facade::indexes::BoundedEntityFieldLookupDenialKind::ExactGenerationUnavailable => WorthQueryAftermathCausalityReadDenial::IndexUnavailable { index_id: denial.index_id() },
        _ => WorthQueryAftermathCausalityReadDenial::Unavailable,
    }
}
