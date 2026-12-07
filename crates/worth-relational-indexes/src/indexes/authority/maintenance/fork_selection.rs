//! Fork cutover carries the source's immutable index selection before exposing the target.
use super::request_payment;
use crate::contracts::history::data::coordinates::BranchId;
use crate::contracts::indexes::data::maintenance::{
    DerivedIndexMaintenanceBudget, DerivedIndexMaintenanceDenial,
    DerivedIndexMaintenanceDenialKind as Denial,
};
use crate::runtime::state::subsystems::indexing::{
    IndexDefinitionReadBinding, PreparedGenerationBatch,
};
use std::sync::Arc;
use worth_relational_branch::internal_port::branch::root::RelationalBranchRoot;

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
                let mut publication = indexes.prepare_generation_batch(
                    Vec::new(), Some(basis), |units, bytes| work.prepare(units, bytes),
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
