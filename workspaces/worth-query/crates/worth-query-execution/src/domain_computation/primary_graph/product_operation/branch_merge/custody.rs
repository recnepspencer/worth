//! What a branch's own custody admits of a merge: the program each side runs and
//! the inbound-capable dispatches still awaiting completion on the source. The verified gates in
//! `worth_merge_algebra::custody_gate` decide; this reads their facts.
use worth_merge_algebra::custody_gate::{
    check_aftermath_settled, check_outbound_dispatch_settled, check_program_epoch, CustodyVerdict,
    ProgramEpoch,
};

use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
use worth_runtime_world::facade::ProductBranchObservation;

use super::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::primary_graph::home_environments::home_product_branch;
use {
    crate::domain_computation::primary_graph::{
        WorthQueryPrimaryGraphApplicationRuntime, WorthQuerySelectedProgramInspection as Program,
    },
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

/// Admit two sides that run one program at one revision. A source on another
/// adopts the target's program, through its transition, before it is merged.
pub(super) fn admit_programs(
    target: &Option<Program>,
    source: &Option<Program>,
) -> Result<(), Denial> {
    // One rank for one program at one revision, another for any other.
    let source_rank = u64::from(target != source);
    let epoch = |held: &Option<Program>, rank| ProgramEpoch {
        rostered: held.is_some(),
        rank,
    };
    refused(check_program_epoch(
        epoch(target, 0),
        epoch(source, source_rank),
    ))
}

/// Admit a source with no inbound-capable dispatch awaiting its completion: one
/// pending publication, or published and awaiting its terminal callback.
pub(in crate::domain_computation::primary_graph::product_operation) fn admit_settled_dispatches(
    in_flight: bool,
) -> Result<(), Denial> {
    refused(check_outbound_dispatch_settled(in_flight))
}

/// The program a branch runs, where the Home rosters its programs.
pub(super) fn selected_program<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    observed: &ProductBranchObservation,
) -> Result<Option<Program>, Denial> {
    use worth_query_execution_contracts::facade::WorthQuerySelectedProgramInspectionDenial as Inspection;
    let branch = home_product_branch(observed.lifecycle_incarnation());
    let selected = application
        .on_branch(branch)
        .select(phase)
        .map_err(|_| Denial::Moved)?;
    match selected.inspect_selected_program() {
        Ok(program) => Ok(Some(program)),
        Err(Inspection::ProgramSupportUnavailable) => Ok(None),
        Err(_) => Err(Denial::RecordUnreadable),
    }
}

pub(super) fn refused(verdict: CustodyVerdict) -> Result<(), Denial> {
    match verdict {
        CustodyVerdict::Admitted => Ok(()),
        CustodyVerdict::AftermathUnsettled => Err(Denial::AftermathUnsettled),
        CustodyVerdict::AftermathCannotRewind => Err(Denial::AftermathCannotRewind),
        CustodyVerdict::ObligationUnsettled => Err(Denial::ObligationUnsettled),
        CustodyVerdict::ProgramVersionMismatch => Err(Denial::ProgramVersionMismatch),
        CustodyVerdict::ExternalDispatchUnsettled => Err(Denial::ExternalDispatchUnsettled),
        CustodyVerdict::ExternalEffectCannotRewind => Err(Denial::ExternalEffectCannotRewind),
    }
}

/// A live gesture owns a pending workspace change on its source occurrence.
pub(in crate::domain_computation::primary_graph::product_operation) fn lock_settled_gestures<
    'a,
    Schema: ApplicationSchema,
>(
    application: &'a WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    target: &ProductBranchObservation,
    source: &ProductBranchObservation,
) -> Result<std::sync::MutexGuard<'a, ()>, Denial> {
    let turn = application
        .inner
        .runtime
        .product_runtime_ref()
        .workspace_gesture_turn();
    let occurrences = [target, source].map(|branch| branch.lifecycle_incarnation().ordinal());
    match application
        .branches()
        .has_unsettled_gesture_on(execution, occurrences)
    {
        Ok(false) => Ok(turn),
        Ok(true) => Err(Denial::WorkspaceGestureUnsettled),
        Err(_) => Err(Denial::WorkspaceGestureCustodyUnavailable),
    }
}

/// Hold the recovery issue fence through transfer. A journal transition with
/// indeterminate fate cannot certify a clear branch.
pub(in crate::domain_computation::primary_graph::product_operation) fn lock_settled_aftermath<
    'a,
    Schema: ApplicationSchema,
>(
    application: &'a WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    target: &ProductBranchObservation,
    source: &ProductBranchObservation,
) -> Result<std::sync::MutexGuard<'a, ()>, Denial> {
    let runtime = &application.inner.runtime;
    let branches = [target, source].map(ProductBranchObservation::lifecycle_incarnation);
    let registry = runtime.recovery_handles_ref();
    let fence = registry.lock_minting();
    let journal = runtime.dispatch_journal_ref();
    let open = |branch: worth_runtime_world::facade::ProductBranchIncarnation| {
        if journal.is_durable() {
            journal
                .recovery_claim_open_on(branch.ordinal())
                .map_err(|_| Denial::AftermathCustodyUnavailable)
        } else {
            Ok(registry.has_live_claim_on(branch))
        }
    };
    refused(check_aftermath_settled(
        open(branches[0])?,
        open(branches[1])?,
    ))?;
    Ok(fence)
}
