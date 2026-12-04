//! Policy and delivery bounds carried by future requests from this session.
use std::num::NonZeroUsize;
use std::time::Instant;

use worth_foundational::facade::{ExecutionBudget, ExecutionRequestPolicy};
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAdmissionClock, WorthQueryCancellationToken,
};
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::product::WorthQueryProductBranch;

use super::WorthQueryHostSession;

impl<Schema: ApplicationSchema, Program> WorthQueryHostSession<'_, Schema, Program> {
    /// Replaces this session's bounded execution policy.
    pub const fn with_policy(mut self, policy: ExecutionRequestPolicy) -> Self {
        self.settings.policy = policy;
        self
    }

    /// Selects placement for future requests under the installed Home's limits.
    pub const fn with_placement(
        mut self,
        placement: worth_execution::workers::ExecutionPlacement,
    ) -> Self {
        self.settings.policy = placement.apply_to(self.settings.policy);
        self
    }

    /// Replaces only the execution budget inside this session's policy.
    pub const fn with_budget(mut self, budget: ExecutionBudget) -> Self {
        let policy = self.settings.policy;
        self.settings.policy =
            ExecutionRequestPolicy::new(policy.posture(), policy.determinism(), budget);
        self
    }

    /// Replaces the admission clock used when opening fresh request scopes.
    pub fn with_clock(mut self, clock: WorthQueryAdmissionClock) -> Self {
        self.settings.clock = clock;
        self
    }

    /// Attaches a wall-clock deadline to fresh request scopes built by this session.
    pub const fn with_deadline(mut self, deadline: Option<Instant>) -> Self {
        self.settings.deadline = deadline;
        self
    }

    /// Attaches a cancellation token to fresh request scopes built by this session.
    pub fn with_cancellation(mut self, cancellation: WorthQueryCancellationToken) -> Self {
        self.settings.cancellation = Some(cancellation);
        self
    }

    /// Configures bounded ring buffer and result limits for live subscriptions.
    pub const fn with_live_limits(
        mut self,
        buffer_capacity: usize,
        maximum_results: usize,
    ) -> Self {
        self.settings.live_buffer_capacity = buffer_capacity;
        self.settings.live_maximum_results = Some(maximum_results);
        self
    }

    /// Narrows the per-query result limit ceiling for one-shot, live, and watch reads.
    pub const fn with_result_limit(mut self, maximum_results: NonZeroUsize) -> Self {
        self.settings.query_result_limit = Some(maximum_results);
        self
    }

    /// Targets a specific product branch (such as a [`WorthQueryPreviewFork::branch`](crate::application_home::WorthQueryPreviewFork::branch)).
    pub const fn on_branch(mut self, branch: WorthQueryProductBranch) -> Self {
        self.settings.branch = branch;
        self.settings.follows_workspace = false;
        self
    }
}
