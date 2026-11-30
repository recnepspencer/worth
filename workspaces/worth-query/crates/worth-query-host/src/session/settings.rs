use std::{num::NonZeroUsize, time::Instant};

use worth_foundational::facade::ExecutionRequestPolicy;
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAdmissionClock, WorthQueryAuthenticatedExternalPrincipal, WorthQueryCancellationToken,
};
use worth_query_execution::facade::product::WorthQueryProductBranch;

/// Everything a session decides besides the Home it reaches: shared verbatim
/// by a borrowed session and the per-call sessions of an owned one.
pub(super) struct SessionSettings<Schema> {
    pub(super) principal: WorthQueryAuthenticatedExternalPrincipal<Schema>,
    pub(super) renewal: Option<std::sync::Arc<super::renewal::RenewingPrincipal<Schema>>>,
    pub(super) branch: WorthQueryProductBranch,
    /// Owned calls refresh the serving branch on entry unless explicitly pinned.
    pub(super) follows_workspace: bool,
    pub(super) clock: WorthQueryAdmissionClock,
    pub(super) policy: ExecutionRequestPolicy,
    pub(super) deadline: Option<Instant>,
    pub(super) cancellation: Option<WorthQueryCancellationToken>,
    pub(super) live_buffer_capacity: usize,
    pub(super) live_maximum_results: Option<usize>,
    pub(super) live_delivery:
        Option<worth_query_execution::facade::primary_graph::BridgeLiveSubscriptionOptions>,
    pub(super) live_wake: Option<
        std::sync::Arc<worth_query_execution::facade::primary_graph::BridgeLiveSubscriptionWake>,
    >,
    pub(super) query_result_limit: Option<NonZeroUsize>,
    pub(super) work_ledger: Option<std::sync::Arc<worth_execution::WorkLedgerSink>>,
}

impl<Schema> SessionSettings<Schema> {
    pub(super) fn new(
        principal: WorthQueryAuthenticatedExternalPrincipal<Schema>,
        branch: WorthQueryProductBranch,
        policy: ExecutionRequestPolicy,
    ) -> Self {
        Self {
            clock: principal.clock().clone(),
            principal,
            renewal: None,
            branch,
            follows_workspace: true,
            policy,
            deadline: None,
            cancellation: None,
            live_buffer_capacity: super::DEFAULT_LIVE_BUFFER_CAPACITY,
            live_maximum_results: None,
            live_delivery: None,
            live_wake: None,
            query_result_limit: None,
            work_ledger: None,
        }
    }
}

impl<Schema> Clone for SessionSettings<Schema> {
    fn clone(&self) -> Self {
        Self {
            principal: self.principal.clone(),
            renewal: self.renewal.clone(),
            branch: self.branch,
            follows_workspace: self.follows_workspace,
            clock: self.clock.clone(),
            policy: self.policy,
            deadline: self.deadline,
            cancellation: self.cancellation.clone(),
            live_buffer_capacity: self.live_buffer_capacity,
            live_maximum_results: self.live_maximum_results,
            live_delivery: self.live_delivery,
            live_wake: self.live_wake.clone(),
            query_result_limit: self.query_result_limit,
            work_ledger: self.work_ledger.clone(),
        }
    }
}
