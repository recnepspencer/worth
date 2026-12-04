//! Current authority and product basis for a prepared application commit.

use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;

use super::{
    commit_outcome_from_authorization_denial, denied, denied_with_detail, DenialStage,
    WorthQueryAdmittedApplicationOperation, WorthQueryApplicationCommitDenial,
    WorthQueryApplicationCommitOutcome, WorthQueryApplicationSnapshotLease,
    WorthQueryElevationCommitCurrentness,
};
use crate::domain_computation::execution_runtime::product_world::WorthQueryProductRuntime;
use crate::domain_computation::primary_graph::application_output_demand::WorthQueryOutputDemandRegistry;
use crate::domain_computation::primary_graph::program_occurrence::WorthQueryInstalledProgramSupport;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeBranchLifecycleInternalPort as _;

pub fn select_current_product(
    product: &WorthQueryProductRuntime,
    demands: &WorthQueryOutputDemandRegistry,
    retained: &crate::basis::WorthQueryProductBranchLease,
) -> Result<crate::basis::WorthQueryProductBranchLease, WorthQueryApplicationCommitOutcome> {
    demands
        .admit_with_observation_room(|| {
            product.admit_product_occurrence(retained.observation().lifecycle_incarnation())
        })
        .map_err(|denial| {
            denied_with_detail(
                DenialStage::DecisionReadSet,
                format!("current product admission: {denial:?}"),
            )
        })
}

/// Keep the original decision facts, but select one new publication basis before
/// provider affinity is minted. Every fact is subsequently compared on this
/// exact snapshot; Relational admission and World's publication CAS still reject
/// any further head movement. Exact-parent candidates retain their old basis.
pub fn readmit_current_basis<Schema, Operation, Input, Scope>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    program: Option<&WorthQueryInstalledProgramSupport<Schema>>,
    admission: &mut WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
    retained: WorthQueryApplicationSnapshotLease,
    mut current: crate::basis::WorthQueryProductBranchLease,
    ordinary: bool,
) -> Result<WorthQueryApplicationSnapshotLease, WorthQueryApplicationCommitOutcome> {
    if !ordinary
        || admission.has_elevation_lifecycle_binding()
        || retained.product().has_same_selected_occurrence(&current)
        || retained.product().signal_basis().descriptor() != current.signal_basis().descriptor()
        || retained
            .product()
            .observation()
            .basis()
            .correspondence_basis()
            != current.observation().basis().correspondence_basis()
    {
        return Ok(retained);
    }
    current
        .carry_selected_program_source_from(retained.product())
        .map_err(|denial| {
            denied_with_detail(
                DenialStage::DecisionReadSet,
                format!("current product program source: {denial:?}"),
            )
        })?;
    let current_admission = acquire_current_lease(execution, &retained, current.retained_clone())?;
    if let Some(support) = program {
        super::super::super::program_occurrence_gate::require_readmitted_program_matches(
            execution,
            support,
            &retained,
            &current_admission,
        )
        .map_err(WorthQueryApplicationCommitOutcome::Denied)?;
    }
    admission
        .graph_work_mut()
        .readmit_mutation_lease(retained.product(), Box::new(current_admission))
        .map_err(|_| denied(DenialStage::DecisionReadSet))?;
    let current_decision = acquire_current_lease(execution, &retained, current)?;
    // No handler rerun or fact replacement: comparison uses the sealed values.
    Ok(current_decision)
}

fn acquire_current_lease(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    retained: &WorthQueryApplicationSnapshotLease,
    product: crate::basis::WorthQueryProductBranchLease,
) -> Result<WorthQueryApplicationSnapshotLease, WorthQueryApplicationCommitOutcome> {
    use crate::domain_computation::primary_graph::application_attempt::snapshot_lease::WorthQueryApplicationSnapshotLeaseDenial as Denial;
    WorthQueryApplicationSnapshotLease::acquire(
        execution,
        retained.handle().clone(),
        std::sync::Arc::clone(&retained.layout),
        product,
    )
    .map_err(|denial| {
        WorthQueryApplicationCommitOutcome::Denied(match denial {
            Denial::ActiveSnapshotCapacityExhausted {
                maximum_active_snapshots,
            } => WorthQueryApplicationCommitDenial::active_snapshot_capacity_exhausted(
                DenialStage::DecisionReadSet,
                maximum_active_snapshots,
            ),
            Denial::SnapshotIdentityExhausted => {
                WorthQueryApplicationCommitDenial::snapshot_identity_exhausted(
                    DenialStage::DecisionReadSet,
                )
            }
            Denial::ForeignRuntime => {
                WorthQueryApplicationCommitDenial::provider_rejected(DenialStage::DecisionReadSet)
            }
        })
    })
}

pub fn validate_operation_currentness<Schema, Operation, Input, Scope>(
    admission: &WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
) -> Result<(), WorthQueryApplicationCommitOutcome> {
    admission.validate_current_authority().map_err(|denial| {
        commit_outcome_from_authorization_denial(denial, DenialStage::DecisionReadSet)
    })
}

pub(super) fn validate_elevation_currentness(
    admitted_at: Result<
        worth_foundational::facade::CanonicalTimestamp,
        crate::domain_computation::runtime_time::WorthQueryRuntimeTimeDenial,
    >,
    elevation_currentness: WorthQueryElevationCommitCurrentness,
) -> Result<(), WorthQueryApplicationCommitOutcome> {
    if !admitted_at.is_ok_and(|instant| elevation_currentness.remains_current_at(instant)) {
        Err(denied(DenialStage::DecisionReadSet))
    } else {
        Ok(())
    }
}

/// The workflow cutoff uses the instant admitted during preparation.
pub fn validate_workflow_deadline(
    deadline: Option<super::super::super::super::workflow_deadline::WorkflowDeadline>,
) -> Result<(), WorthQueryApplicationCommitOutcome> {
    deadline.map_or(Ok(()), |deadline| {
        deadline.check().map_err(|denial| {
            WorthQueryApplicationCommitOutcome::Denied(
                WorthQueryApplicationCommitDenial::workflow_settlement_denied(&denial),
            )
        })
    })
}
