//! Selected-field currency and request construction use the original native payer.
use super::{MaintenanceWork, PreparedRefresh};
use crate::contracts::execution::denial_cause::RelationalExecutionDenialCause as Cause;
use crate::runtime::state::subsystems::indexing::IndexingSubsystem;
use worth_relational_branch::internal_port::mvcc::observation::RelationalBranchObservation;

use crate::contracts::indexes::data::definition::{DerivedIndexId, DerivedIndexKind};
use crate::contracts::indexes::data::maintenance::{
    DerivedIndexMaintenanceBudget, DerivedIndexMaintenanceDenial,
    DerivedIndexMaintenanceDenialKind as Denial, SelectedIndexGenerationAdmissionStop,
};
use crate::contracts::indexes::data::selected_read_work::SelectedIndexReadWork;
use worth_relational_branch::internal_port::branch::basis::AdmittedRelationalBranchBasis;
use worth_relational_branch::internal_port::indexes::data::DerivedIndexBuildRequest;

/// The selections use exact or authentic fork generations. Population
/// reconstruction is refused. Deduplication uses O(n log n) work and O(n)
/// scratch, pre-admitted on the same request as the batch refresh.
pub fn ensure_selected_field_indexes_for_basis(
    indexes: &IndexingSubsystem,
    input: &[DerivedIndexId],
    entity_only: bool,
    basis: &AdmittedRelationalBranchBasis,
    budget: DerivedIndexMaintenanceBudget,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    mut require_projection: impl FnMut(&RelationalBranchObservation) -> Result<(), Denial>,
    mut prepare: impl FnMut(
        &DerivedIndexBuildRequest,
        &mut MaintenanceWork<'_, '_, '_>,
    ) -> Result<PreparedRefresh, Denial>,
) -> Result<(), DerivedIndexMaintenanceDenial> {
    let Some(&first) = input.first() else {
        return Ok(());
    };
    super::request_payment::run(execution, budget, |work| {
        work.restrict_to_field_indexes();
        let count = input.len();
        let levels = u64::from(usize::BITS - (count - 1).leading_zeros()) + 1;
        let sort_work = (count as u64)
            .checked_mul(levels)
            .ok_or(Denial::Execution(Cause::WorkCounterOverflow))?;
        let mut stack = [first; 4];
        let mut scratch = Vec::new();
        let selected = if count <= stack.len() {
            work.prepare(sort_work, 0)?;
            stack[..count].copy_from_slice(input);
            &mut stack[..count]
        } else {
            work.prepare(sort_work, selection_bytes(count)?)?;
            scratch
                .try_reserve_exact(count)
                .map_err(|_| allocation_failed())?;
            scratch.extend_from_slice(input);
            &mut scratch[..]
        };
        selected.sort_unstable();
        work.prepare(0, 0)?;

        let branch_bytes = basis.identity().branch_id().0.len() as u64;
        work.prepare(
            branch_bytes
                .checked_add(2)
                .ok_or(Denial::WorkBudgetExceeded)?,
            branch_bytes,
        )?;
        let observation = basis.observation();
        // Even a warm catalog hit must validate the exact root's owner.
        require_projection(&observation)?;
        let stale_count = retain_stale(indexes, &observation, selected, entity_only, work)?;
        if stale_count == 0 {
            return Ok(());
        }
        let Some(source_commit_id) = observation.commit_id() else {
            return if entity_only {
                Ok(())
            } else {
                Err(Denial::CommitMismatch)
            };
        };
        let branch = observation.identity().branch_id();
        let bytes = branch_bytes
            .checked_add(selection_bytes(stale_count)?)
            .ok_or(Denial::WorkBudgetExceeded)?;
        work.prepare(
            branch_bytes
                .checked_add(stale_count as u64)
                .ok_or(Denial::WorkBudgetExceeded)?,
            bytes,
        )?;
        let mut index_ids = Vec::new();
        index_ids
            .try_reserve_exact(stale_count)
            .map_err(|_| allocation_failed())?;
        index_ids.extend_from_slice(&selected[..stale_count]);
        let request = DerivedIndexBuildRequest {
            source_commit_id,
            branch_id: branch.clone(),
            index_ids,
        };
        let prepared = prepare(&request, work)?;
        let generations = prepared.publish_admitted(indexes, work)?;
        if generations.len() != stale_count {
            return Err(Denial::IndexUnavailable(request.index_ids[0]));
        }
        Ok(())
    })
    .map(|_| ())
}

fn retain_stale(
    indexes: &IndexingSubsystem,
    observation: &RelationalBranchObservation,
    selected: &mut [DerivedIndexId],
    entity_only: bool,
    work: &mut MaintenanceWork<'_, '_, '_>,
) -> Result<usize, Denial> {
    let mut stale_count = 0;
    let mut previous = None;
    for offset in 0..selected.len() {
        let index = selected[offset];
        if previous == Some(index) {
            continue;
        }
        previous = Some(index);
        work.prepare(SelectedIndexReadWork::MAXIMUM_ORDERED_DESCENT_WORK + 1, 0)?;
        let definition = indexes
            .definition(index)
            .ok_or(Denial::IndexUnavailable(index))?;
        match &definition.kind {
            DerivedIndexKind::EntityField { .. } => {}
            DerivedIndexKind::RelationField { .. } if !entity_only => {}
            _ => return Err(Denial::GenerationKindMismatch(index)),
        }
        let current = indexes
            .has_published_generation_for_observation_admitted(
                index,
                observation,
                |quote, bytes| {
                    let (SelectedIndexReadWork::Operation(units)
                    | SelectedIndexReadWork::OrderedNavigation(units)) = quote;
                    work.prepare(units, bytes)
                },
            )
            .map_err(|stop| match stop {
                SelectedIndexGenerationAdmissionStop::Admission(stop) => stop,
                SelectedIndexGenerationAdmissionStop::AccountingOverflow => {
                    Denial::WorkBudgetExceeded
                }
            })?;
        if !current {
            selected[stale_count] = index;
            stale_count += 1;
        }
    }
    Ok(stale_count)
}

fn selection_bytes(count: usize) -> Result<u64, Denial> {
    count
        .checked_mul(size_of::<DerivedIndexId>())
        .and_then(|bytes| u64::try_from(bytes).ok())
        .ok_or(Denial::Execution(Cause::ChargedBytesOverflow))
}

fn allocation_failed() -> Denial {
    Denial::Execution(Cause::AllocationFailed)
}
