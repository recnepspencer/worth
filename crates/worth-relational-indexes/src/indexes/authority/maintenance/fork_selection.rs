//! Fork and navigation cutovers carry the exact root's immutable index selection.
use super::request_payment;
use crate::contracts::history::data::coordinates::BranchId;
use crate::contracts::indexes::data::maintenance::{
    DerivedIndexMaintenanceBudget, DerivedIndexMaintenanceDenial,
    DerivedIndexMaintenanceDenialKind as Denial,
};
use crate::runtime::state::subsystems::indexing::{
    IndexDefinitionReadBinding, IndexingSubsystem, PreparedGenerationBatch,
    PreparedIndexBasisSelection,
};
use std::sync::Arc;
use worth_relational_branch::internal_port::branch::root::RelationalBranchRoot;
use worth_relational_branch::internal_port::indexes::data::DerivedIndexGeneration;

use super::work::MaintenanceWork;

enum SelectionScope {
    Inherit,
    Navigate,
}

pub struct PreparedForkIndexSelection {
    publication: PreparedGenerationBatch,
    _funding: worth_execution::ExecutionMemoryReservation,
}
impl PreparedForkIndexSelection {
    pub fn publish(self) {
        let Self {
            mut publication,
            _funding: funding,
        } = self;
        publication.publish_admitted();
        drop(publication);
        drop(funding);
    }
}
impl IndexDefinitionReadBinding {
    pub fn prepare_fork_selection(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        source: &BranchId,
        target: &BranchId,
        root: &Arc<RelationalBranchRoot>,
    ) -> Result<Option<PreparedForkIndexSelection>, DerivedIndexMaintenanceDenial> {
        self.prepare_branch_selection(execution, source, target, root, SelectionScope::Inherit)
    }

    /// Reissue scoped generations on the selecting branch before the cutover.
    /// A navigation can survive retirement of the branch that authored its
    /// selected root, so its cold checkpoint needs its own scoped selections.
    pub fn prepare_navigation_selection(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        source: &BranchId,
        target: &BranchId,
        root: &Arc<RelationalBranchRoot>,
    ) -> Result<Option<PreparedForkIndexSelection>, DerivedIndexMaintenanceDenial> {
        self.prepare_branch_selection(execution, source, target, root, SelectionScope::Navigate)
    }

    fn prepare_branch_selection(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        source: &BranchId,
        target: &BranchId,
        root: &Arc<RelationalBranchRoot>,
        scope: SelectionScope,
    ) -> Result<Option<PreparedForkIndexSelection>, DerivedIndexMaintenanceDenial> {
        let indexes = self.indexing_subsystem();
        // A checkpoint-admitted root carries the receipt without the original envelope.
        let Some(receipt) = root.commit_receipt() else {
            return Ok(None);
        };
        if indexes.with_definitions(|definitions| definitions.is_empty()) {
            return Ok(None);
        }
        let (prepared, _) = request_payment::run(
            execution,
            DerivedIndexMaintenanceBudget {
                maximum_work_units: None,
                maximum_cold_record_slots: Some(0),
                maximum_derived_rows: None,
            },
            |work| {
                let schema = root.schema_authority().schema_version();
                // A navigation can revisit a root whose target selection already
                // carries the indexes readmitted there. Keep that selection.
                match indexes.require_basis_selection(
                    target,
                    receipt.commit_id,
                    receipt.version_id,
                    Some(schema),
                    |units, bytes| work.prepare(units, bytes),
                ) {
                    Ok(()) => return Ok(None),
                    Err(Denial::ColdReconstructionRequired) => {}
                    Err(stop) => return Err(stop),
                }
                let basis = indexes.prepare_basis_selection(
                    target,
                    receipt.commit_id,
                    receipt.version_id,
                    schema,
                    source,
                    receipt.commit_id,
                    receipt.version_id,
                    &mut |units, bytes| work.prepare(units, bytes),
                );
                let basis = match basis {
                    Ok(basis) => basis,
                    // A fork does not invent or reconstruct a missing derived predecessor.
                    Err(Denial::ColdReconstructionRequired) => return Ok(None),
                    Err(stop) => return Err(stop),
                };
                let generations = match scope {
                    SelectionScope::Inherit => Vec::new(),
                    SelectionScope::Navigate => reissue_scoped_generations(&indexes, &basis, work)?,
                };
                let mut publication = indexes.prepare_generation_batch(
                    generations, Some(basis), |units, bytes| work.prepare(units, bytes),
                ).map_err(|stop| match stop {
                    crate::contracts::indexes::data::maintenance::SelectedIndexGenerationAdmissionStop::Admission(stop) => stop,
                    crate::contracts::indexes::data::maintenance::SelectedIndexGenerationAdmissionStop::AccountingOverflow => Denial::WorkBudgetExceeded,
                })?;
                publication.admit_actual_geometry(|units, bytes| work.prepare(units, bytes))
                    .map_err(|stop| match stop {
                        crate::contracts::indexes::data::maintenance::SelectedIndexGenerationAdmissionStop::Admission(stop) => stop,
                        crate::contracts::indexes::data::maintenance::SelectedIndexGenerationAdmissionStop::AccountingOverflow => Denial::WorkBudgetExceeded,
                    })?;
                Ok(Some(publication))
            },
        )?;
        let (prepared, funding) = prepared.into_funded_parts();
        Ok(prepared.map(|publication| PreparedForkIndexSelection {
            publication,
            _funding: funding,
        }))
    }
}

/// Rebind precise selected entries by sharing their persistent row roots.
/// Work scales with the selected index bindings, independently of row count.
fn reissue_scoped_generations(
    indexes: &IndexingSubsystem,
    basis: &PreparedIndexBasisSelection,
    work: &mut MaintenanceWork<'_, '_, '_>,
) -> Result<Vec<DerivedIndexGeneration>, Denial> {
    use super::super::{prepared_generation, IndexGenerationPublicationBasis};
    use crate::contracts::indexes::data::definition::DerivedIndexGenerationId;

    let (bindings, foreign) = basis.foreign_scoped_generations();
    let width = basis.branch.clone_allocation_bytes() as u64;
    let levels = u64::from(usize::BITS - bindings.leading_zeros()) + 1;
    work.prepare((bindings as u64).saturating_mul(levels), width)?;
    let issuance = IndexGenerationPublicationBasis {
        source_commit_id: basis.commit,
        branch_id: basis.branch.clone(),
        version_id: basis.version,
        schema_version: basis.schema,
    };
    let mut generations = Vec::new();
    for carried in foreign {
        work.grow_vec(&mut generations)?;
        work.prepare(1, width.checked_mul(2).ok_or(Denial::WorkBudgetExceeded)?)?;
        let generation_id = indexes
            .next_generation_id()
            .ok_or(Denial::GenerationIdentityExhausted)?;
        generations.push(prepared_generation(
            &issuance,
            DerivedIndexGenerationId(generation_id),
            carried.index_id,
            carried.entries.clone(),
        ));
    }
    Ok(generations)
}
