use super::super::WorthQueryConditionalAuthoritativeDeliveryFailure;
use worth_query_execution_runtime::facade::ports::AdvancementPhaseInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_relational::facade::publication::CommitTouchInterest;
use worth_runtime_bridge::facade::{
    BridgeConditionalExecutionView, BridgeConditionalSignalBasisBinding,
};

use super::{
    ErasedClockObservationOutcome, WorthQueryConditionalClockObservationFailureKind,
    WorthQueryConditionalTruthBasis,
};
use crate::domain_computation::primary_graph::conditional_operation::signal_decision_reentry::WorthQueryRetainedConditionalWake;

pub(super) struct AuthoritativeClockWork<'a, Schema> {
    pub(super) runtime:
        &'a crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<
            Schema,
        >,
    pub(super) bridge: &'a BridgeConditionalExecutionView<'a>,
    pub(super) clock_observation:
        &'a worth_runtime_bridge::facade::BridgeManagedClockObservationParts<'a>,
    pub(super) signal_basis: &'a BridgeConditionalSignalBasisBinding,
    pub(super) relational_branch: &'a worth_relational::facade::history::BranchId,
    pub(super) relational_commit_ceiling: Option<worth_relational::facade::history::CommitId>,
    pub(super) cursor: &'a mut Option<worth_relational::facade::publication::PatchStreamPosition>,
    pub(super) maximum_commits: usize,
    pub(super) interest: CommitTouchInterest<'a>,
    /// Receives every invalidation consumed from the subscription, so a
    /// later failure or refused reading cannot drop it.
    pub(super) pending: &'a mut super::BridgePendingGranularInvalidations,
    pub(super) retained_wakes: &'a mut [WorthQueryRetainedConditionalWake],
    pub(super) runtime_binding_identity: &'a str,
    pub(super) runtime_capability_identity: u64,
    pub(super) truth: &'a WorthQueryConditionalTruthBasis,
}

pub(super) struct AuthoritativeClockProgress {
    pub(super) commit_count: usize,
    pub(super) work_remaining: bool,
    pub(super) caught_up_to_latest: bool,
}

/// Why authoritative progression stopped before the clock advance.
pub(super) enum AuthoritativeClockStop {
    Failed(ErasedClockObservationOutcome),
}

pub(super) fn reconsider_authoritative_clock_work<Schema>(
    phase: &WorthQueryAdvancementPhase<'_>,

    work: AuthoritativeClockWork<'_, Schema>,
) -> Result<AuthoritativeClockProgress, AuthoritativeClockStop> {
    let execution = phase
        .request_for_owner(work.truth.owner_identity())
        .map_err(|_| {
            AuthoritativeClockStop::Failed(runtime_rejection(
                "conditional progression requires its admitted runtime".to_owned(),
            ))
        })?;
    let commits = super::super::authoritative_reconsideration::relevant_authoritative_commits(
        &execution,
        work.runtime,
        work.relational_branch,
        work.relational_commit_ceiling,
        *work.cursor,
        work.maximum_commits,
        work.interest,
    )
    .map_err(|cause| {
        delivery_stop(WorthQueryConditionalAuthoritativeDeliveryFailure::TouchFeed(cause))
    })?;
    let commit_count = commits.commit_count();
    let delivered = super::super::authoritative_reconsideration::deliver_authoritative_commits(
        execution,
        work.bridge,
        work.signal_basis,
        work.clock_observation,
        work.cursor,
        commits,
        work.retained_wakes,
        work.runtime_binding_identity,
        work.runtime_capability_identity,
        work.truth,
        work.pending,
    )
    .map_err(delivery_stop)?;
    Ok(AuthoritativeClockProgress {
        commit_count,
        work_remaining: delivered.work_remaining,
        caught_up_to_latest: delivered.caught_up_to_latest,
    })
}

pub(super) fn runtime_rejection(detail: String) -> ErasedClockObservationOutcome {
    ErasedClockObservationOutcome::Failed {
        kind: WorthQueryConditionalClockObservationFailureKind::RuntimeRejected,
        detail,
    }
}

fn delivery_stop(
    cause: WorthQueryConditionalAuthoritativeDeliveryFailure,
) -> AuthoritativeClockStop {
    AuthoritativeClockStop::Failed(ErasedClockObservationOutcome::Failed {
        detail: "authoritative delivery refused".to_owned(),
        kind: WorthQueryConditionalClockObservationFailureKind::AuthoritativeDelivery(cause),
    })
}
