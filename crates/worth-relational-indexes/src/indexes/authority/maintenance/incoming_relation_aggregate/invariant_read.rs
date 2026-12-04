//! An invariant reads the retained generation with only its own candidate's delta applied.
use super::*;
use crate::contracts::indexes::data::{
    incoming_relation_aggregate::{
        IncomingRelationAggregate as Aggregate, IncomingRelationAggregateDenial as Refusal,
    },
    maintenance::DerivedIndexMaintenanceBudget,
};
use crate::runtime::state::subsystems::indexing::IndexDefinitionReadBinding;
use worth_relational_branch::internal_port::branch::selected_read::SelectedRelationalBranchRead;
use worth_relational_branch::internal_port::branch::structural_state::StructuralStateView;
use worth_relational_storage::internal_port::storage::overlay::working_state::WorkingState;

impl IndexDefinitionReadBinding {
    /// Visits only touched slots and their changed memberships, plus ordered index lookups.
    pub fn preview_incoming_aggregate(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        (basis, working, after): (
            &SelectedRelationalBranchRead<'_>,
            Option<&WorkingState>,
            &StructuralStateView<'_>,
        ),
        (relation_kind, target_kind, field): (KindId, KindId, &AspectFieldLocator),
        target: EntityId,
        debit: &dyn Fn(
            u64,
        ) -> Result<
            (),
            crate::contracts::execution::denial_cause::RelationalExecutionDenialCause,
        >,
    ) -> Result<Aggregate, Refusal> {
        let indexes = self.indexing_subsystem();
        let budget = DerivedIndexMaintenanceBudget {
            maximum_work_units: None,
            maximum_cold_record_slots: Some(0),
            maximum_derived_rows: None,
        };
        let mut memory = execution
            .reserve_retained_memory(0)
            .map_err(|cause| Refusal::Execution(cause.into()))?;
        let mut refused = None;
        let result = execution.run_native_with_checkpoint(|context| {
            let mut prepare = |units, bytes| {
                let result = (|| {
                    debit(units)?;
                    context.checkpoint(units).map_err(crate::contracts::execution::denial_cause::RelationalExecutionDenialCause::from)?;
                    if let Some(memory) = &mut memory {
                        let next = memory.bytes().checked_add(bytes).ok_or(
                            crate::contracts::execution::denial_cause::RelationalExecutionDenialCause::ChargedBytesOverflow,
                        )?;
                        memory.resize(next).map_err(|denial| {
                            crate::contracts::execution::denial::lease_denial(
                                worth_execution::LeaseDenial::MemoryExhausted(denial),
                            )
                        })?;
                    }
                    Ok(())
                })();
                result.map_err(|cause| {
                    refused = Some(cause);
                    super::super::work::MaintenanceAdmissionRefusal
                })
            };
            let work = &mut MaintenanceWork::admitted(budget, &mut prepare);
            let contract = Contract { relation_kind, target_kind, source_field: field, op: Op::SumI64 };
            let view = basis.selected().root().map(|root| IndexRootView::new(root.clone()));
            let generation = if let Some(view) = &view {
                let evidence = view.root().commit_evidence().ok_or(Denial::BeforeRootMismatch)?;
                let index = indexes.with_definitions(|definitions| {
                    work.charge(definitions.len())?;
                    Ok::<_, Denial>(definitions.values().find_map(|definition| match &definition.kind {
                        DerivedIndexKind::IncomingRelationFieldAggregate {
                            relation_kind: relation, target_kind: kind, source_field, op: Op::SumI64,
                        } if *relation == relation_kind && *kind == target_kind && source_field == field
                            => Some(definition.index_id),
                        _ => None,
                    }))
                })?.ok_or(Denial::BeforeRootMismatch)?;
                let (_, generation, _) = indexes.maintenance_inputs_admitted(
                    index, None, evidence.authoring_branch(), evidence.receipt().commit_id, basis.version_id(),
                    None, |steps, bytes| work.prepare(steps, bytes),
                ).map_err(|cause| match cause {
                    crate::contracts::indexes::data::maintenance::SelectedIndexGenerationAdmissionStop::Admission(cause) => cause,
                    crate::contracts::indexes::data::maintenance::SelectedIndexGenerationAdmissionStop::AccountingOverflow =>
                        Denial::Execution(crate::contracts::execution::denial_cause::RelationalExecutionDenialCause::ChargedBytesOverflow),
                })?.ok_or(Denial::BeforeRootMismatch)?;
                Some(generation.ok_or(Denial::BeforeRootMismatch)?)
            } else {
                None
            };
            let empty = Default::default();
            let state = match generation.as_deref().map(|generation| &generation.entries) {
                Some(crate::branch::indexes::data::DerivedIndexEntries::IncomingRelationFieldAggregate(index)) => index,
                None => &empty,
                _ => return Err(Denial::BeforeRootMismatch),
            };
            work.lookup(state.totals.len(), 1)?;
            let prior = state.totals.get(&target)
                .and_then(|row| row.get(0)).copied().unwrap_or_default();
            let Some(working) = working else { return Ok(prior) };
            let before = StructuralStateView::new(basis, basis.version_id());
            let changes = super::super::change_routing::ChangeRouting::for_candidate(
                &before, after, working, work,
            )?;
            super::preview_delta::reduce(
                execution, state, prior, target, contract, &changes, view.as_ref(), after, work,
            )
        }).map_err(|cause| Refusal::Execution(cause.into()))?.0;
        if let Some(cause) = refused {
            return Err(Refusal::Execution(cause));
        }
        result
            .map_err(|failure| match failure {
                Denial::Execution(cause) => Refusal::Execution(cause),
                _ => Refusal::IndexUnavailable,
            })?
            .evaluate(Op::SumI64)
    }
}
