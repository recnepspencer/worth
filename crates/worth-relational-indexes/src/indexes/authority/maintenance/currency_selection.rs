//! Exact-root selection carry; each read admits its own required generation.
use super::request_payment;
use crate::contracts::indexes::data::maintenance::{
    DerivedIndexMaintenanceBudget, DerivedIndexMaintenanceDenial,
    DerivedIndexMaintenanceDenialKind as Denial, DerivedIndexMaintenanceWork,
};
use crate::runtime::state::subsystems::indexing::IndexingSubsystem;
use worth_relational_branch::internal_port::branch::basis::AdmittedRelationalBranchBasis;
use worth_relational_branch::internal_port::indexes::data::DerivedIndexBuildRequest;
use worth_relational_branch::internal_port::mvcc::observation::RelationalBranchObservationOwnerPort as _;
use worth_relational_branch::internal_port::runtime::state::subsystems::history::HistorySubsystem;

pub fn verify_index_basis_for_commit(
    indexes: &IndexingSubsystem,
    history: &HistorySubsystem,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    commit: &crate::contracts::history::data::commit_receipt::RelationalCommitReceipt,
) -> Result<DerivedIndexMaintenanceWork, DerivedIndexMaintenanceDenial> {
    let budget = DerivedIndexMaintenanceBudget {
        maximum_work_units: None,
        maximum_cold_record_slots: Some(0),
        maximum_derived_rows: None,
    };
    let (_, counts) = request_payment::run(execution, budget, |work| {
        work.lookup(history.branch_count(), commit.branch_id.0.len() + 1)?;
        if history
            .branch_cell(&commit.branch_id)
            .and_then(|cell| cell.root())
            .is_none_or(|root| root.commit_id() != Some(commit.commit_id))
        {
            return Ok(());
        }
        indexes.require_basis_selection(
            &commit.branch_id,
            commit.commit_id,
            commit.version_id,
            None,
            |units, bytes| work.prepare(units, bytes),
        )
    })?;
    Ok(counts)
}

pub fn carry_index_basis_for_basis(
    indexes: &IndexingSubsystem,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    basis: &AdmittedRelationalBranchBasis,
    runtime_identity: u64,
) -> Result<DerivedIndexMaintenanceWork, DerivedIndexMaintenanceDenial> {
    let budget = DerivedIndexMaintenanceBudget {
        maximum_work_units: None,
        maximum_cold_record_slots: Some(0),
        maximum_derived_rows: None,
    };
    let (prepared, counts) = request_payment::run(execution, budget, |work| {
        let observation = basis.observation();
        let root = observation
            .readable_root(runtime_identity)
            .map_err(Denial::Basis)?;
        let Some(envelope) = root.canonical_envelope() else {
            return Ok(None);
        };
        let schema = root.schema_authority().schema_version();
        let branch = observation.identity().branch_id();
        match indexes.require_basis_selection(
            branch,
            envelope.commit.commit_id,
            observation.version_id(),
            Some(schema),
            |units, bytes| work.prepare(units, bytes),
        ) {
            Ok(()) => return Ok(None),
            Err(Denial::ColdReconstructionRequired) => {}
            Err(stop) => return Err(stop),
        }
        if branch == &envelope.branch_context {
            return Err(Denial::ColdReconstructionRequired);
        }
        indexes.require_basis_selection(
            &envelope.branch_context,
            envelope.commit.commit_id,
            observation.version_id(),
            Some(schema),
            |units, bytes| work.prepare(units, bytes),
        )?;
        work.prepare(
            1,
            (branch.0.len()
                + std::mem::size_of::<
                    crate::runtime::state::subsystems::indexing::PreparedIndexBasisSelection,
                >()) as u64,
        )?;
        let basis = indexes.prepare_basis_selection(
            branch,
            envelope.commit.commit_id,
            observation.version_id(),
            schema,
            &envelope.branch_context,
            envelope.commit.commit_id,
            observation.version_id(),
            &mut |units, bytes| work.prepare(units, bytes),
        )?;
        let mut publication = indexes
            .prepare_generation_batch(Vec::new(), Some(basis), |units, bytes| {
                work.prepare(units, bytes)
            })
            .map_err(admission_stop)?;
        publication
            .admit_actual_geometry(|units, bytes| work.prepare(units, bytes))
            .map_err(admission_stop)?;
        Ok(Some(publication))
    })?;
    let (publication, funding) = prepared.into_funded_parts();
    if let Some(mut publication) = publication {
        publication.publish_admitted();
    }
    drop(funding);
    Ok(counts)
}

pub fn installed_build_request(
    indexes: &IndexingSubsystem,
    basis: &AdmittedRelationalBranchBasis,
) -> Result<DerivedIndexBuildRequest, DerivedIndexMaintenanceDenial> {
    let observation = basis.observation();
    let source_commit_id = observation
        .commit_id()
        .ok_or(DerivedIndexMaintenanceDenial {
            kind: Denial::CommitMismatch,
            work: DerivedIndexMaintenanceWork::default(),
        })?;
    Ok(DerivedIndexBuildRequest {
        source_commit_id,
        branch_id: observation.identity().branch_id().clone(),
        index_ids: indexes.with_definitions(|definitions| definitions.keys().copied().collect()),
    })
}

fn admission_stop(
    stop: crate::contracts::indexes::data::maintenance::SelectedIndexGenerationAdmissionStop<
        Denial,
    >,
) -> Denial {
    match stop {
        crate::contracts::indexes::data::maintenance::SelectedIndexGenerationAdmissionStop::Admission(stop) => stop,
        crate::contracts::indexes::data::maintenance::SelectedIndexGenerationAdmissionStop::AccountingOverflow => {
            Denial::WorkBudgetExceeded
        }
    }
}
