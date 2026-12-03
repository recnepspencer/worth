//! Reusable authenticated Host session facade (`home.session(me)`).
//!
//! Each method opens a fresh `WorthQueryRequestScope`, enforces this session's
//! configured `ExecutionRequestPolicy` through a metered lease, re-admits
//! principal and grants on the targeted branch, and executes under explicit
//! finite policy defaults. Nothing caches authority across calls.
use std::borrow::Borrow;
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::Instant;

use worth_execution::{ExecutionAllocationPolicy, ExecutionResourceLease};
use worth_foundational::facade::{ExecutionBudget, ExecutionRequestPolicy};
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAdmissionClock, WorthQueryAuthenticatedExternalPrincipal,
    WorthQueryCancellationSource, WorthQueryCancellationToken, WorthQueryRequestScope,
};
use worth_query_declaration::facade::{
    application_query::{
        ApplicationQueryBinding, ApplicationQueryIntent, ApplicationQueryScopeBinding,
    },
    application_schema::{ApplicationSchema, ApplicationStructuredValueBinding},
};
use worth_query_execution::facade::{
    application_contribution::{WorthQueryAdvancementDenial, WorthQueryAdvancementPhase},
    primary_graph::{
        WorthQueryApplicationCommitReceipt, WorthQueryApplicationUncommitted,
        WorthQueryRecoveredApplicationCommitReceipt,
    },
    product::WorthQueryProductBranch,
};
use worth_query_publication::facade::application_entry::{
    WorthQueryApplicationRequest, WorthQueryApplicationRequestExt,
    WorthQueryApplicationRequestMutationDenial,
};

use crate::application_home::WorthQueryApplicationHome;

mod action;
mod audit;
pub use audit::{SessionAudit, SessionAuditDenial};
mod authority;
pub use authority::{PrincipalModel, SessionAuthority};
mod authority_inventory;
mod batch;
pub use batch::SessionBatch;
pub use owned_batch::OwnedSessionBatch;
pub(crate) mod auto_key;
pub(crate) mod branch_divergence;
mod capability_eligibility;
mod change_stream;
mod collection;
pub use collection::SessionCollection;
pub(crate) mod compute;
pub(crate) mod connectivity;
mod domain_refusal;
mod eligibility;
mod environment;
mod execution;
pub(crate) mod feature_refresh;
mod historical_snapshot;
mod home_access;
mod index_fold;
mod keyed_refusal;
pub use index_fold::{SessionIndex, SessionSnapshotIndex};
pub(crate) mod lease;
mod live;
pub use live::{
    SessionLive, SessionLiveCause, SessionLiveClock, SessionLiveClockDenial, SessionLiveObservation,
};
mod live_governed;
mod live_open;
mod live_slot;
mod live_subscription;
mod managed_index;
mod naming;
pub use naming::{SessionNaming, SessionNamingReadDenial};
mod owned_batch;
mod owned_live_subscription;
mod owned_session;
pub(crate) mod page;
mod preview;
mod query_execution;
mod query_intent;
mod reading;
pub use reading::WorthQueryReadDenial;
mod recovery;
pub use recovery::{RecoveryProgression, SessionRecovery};
mod relation_law;
mod renewal;
mod resources;
pub use resources::{SessionResourceCloseDenial, SessionResources};
pub(crate) mod schedule;
pub use schedule::{SessionSchedule, SessionScheduleDenial};
mod scope_eligibility;
mod settings;
use settings::SessionSettings;
pub(crate) mod snapshot;
mod truth_writeback;
pub use truth_writeback::QueryTruthWritebackAuthority;
mod transaction_tap;
mod work_ledger;
pub use work_ledger::{OperationWorkLedger, SessionWorkLedger};
mod gesture;
mod workflow;
pub use gesture::{
    OwnedPreviewSubscription, OwnedWorkspaceGesture, WorkspaceGestureAdoptDenial,
    WorkspaceHeadReceipt,
};
pub use workflow::{
    SessionWorkflows, WorthQuerySessionWorkflowBirth, WorthQuerySessionWorkflowBirthDenial,
    WorthQuerySessionWorkflowOperationDenial,
};
pub(crate) mod undo;
// Application Home names workspace undo through these, never a flat method.
pub(crate) use undo::{
    denial as step_denial, UndoCursor, UndoDenial, UndoHeadToken, UndoMoveOutcome,
    UndoRewindBarrier, WorkspaceUndoMode,
};
pub(crate) mod workspace;
pub use auto_key::WorthQueryAutoIdempotencyKey;
pub use eligibility::{
    WorthQueryEligibilityDenial, WorthQueryEligibilityRoster, WorthQueryEligibilityVerdict,
};
pub use historical_snapshot::WorthQuerySessionHistoricalSnapshotDenial;
pub(crate) use home_access::SessionHome;
pub use live_subscription::{
    WorthQueryTypedLiveCloseDenial, WorthQueryTypedLiveRefreshDenial,
    WorthQueryTypedLiveSubscription,
};
pub use managed_index::{
    GovernedManagedWatch, WorthQueryTypedManagedIndexRefreshDenial,
    WorthQueryTypedManagedIndexWatch,
};
pub use owned_live_subscription::WorthQueryOwnedLiveSubscription;
pub use owned_session::{
    OwnedSessionIndex, OwnedSessionWorkspace, WorthQueryOwnedSession, WorthQueryOwnedSessionDenial,
};
pub use page::{WorthQueryPage, WorthQueryPageCursor};
pub use preview::{WorthQueryPreviewSubscription, WorthQueryPreviewSubscriptionDenial};
pub use query_intent::{WorthQuerySessionIndexedQuery, WorthQuerySessionQuery};
pub use renewal::{WorthQueryLocalSessionDenial, WorthQuerySessionPrincipalSource};
pub use snapshot::{WorthQuerySessionSnapshot, WorthQuerySessionSnapshotDenial};

const DEFAULT_LIVE_BUFFER_CAPACITY: usize = 64;
const DEFAULT_LIVE_MAXIMUM_RESULTS: usize = 1024;

pub(super) type QueryBinding<S, I> = <I as ApplicationQueryIntent<S>>::Binding;
pub(super) type QueryMarker<S, I> = <QueryBinding<S, I> as ApplicationQueryBinding<S>>::Query;
pub(super) type QueryRow<S, I> = <<QueryBinding<S, I> as ApplicationQueryBinding<S>>::ResultBinding as ApplicationStructuredValueBinding>::Value;
pub(super) type QueryScope<S, I> = <<QueryBinding<S, I> as ApplicationQueryBinding<S>>::ScopeBinding as ApplicationQueryScopeBinding<S>>::Scope;

/// A committed mutation result paired with its live commit receipt.
#[derive(Debug)]
pub struct WorthQuerySessionCommit<ResultValue> {
    pub(super) receipt: WorthQueryApplicationCommitReceipt,
    pub(super) result: ResultValue,
}

impl<ResultValue> WorthQuerySessionCommit<ResultValue> {
    pub const fn receipt(&self) -> &WorthQueryApplicationCommitReceipt {
        &self.receipt
    }

    pub const fn result(&self) -> &ResultValue {
        &self.result
    }

    pub fn into_result(self) -> ResultValue {
        self.result
    }

    pub fn into_parts(self) -> (WorthQueryApplicationCommitReceipt, ResultValue) {
        (self.receipt, self.result)
    }
}

/// Every non-fresh-commit outcome from [`WorthQueryHostSession::run`] and
/// [`WorthQueryHostSession::run_with_key`], preserving typed denials and
/// uncommitted recovery custody without hiding any case.
#[derive(Debug)]
pub enum WorthQuerySessionRunDenial<DomainDenial> {
    Request(WorthQueryApplicationRequestMutationDenial),
    DomainDenied(DomainDenial),
    AlreadyCommitted(WorthQueryApplicationCommitReceipt),
    RecoveredCommitted(WorthQueryRecoveredApplicationCommitReceipt),
    IdempotencyIntentDrift,
    /// All bounded deterministic auto-idempotency probe slots were already occupied.
    AutoIdempotencyKeysExhausted,
    Cancelled,
    DeadlineExceeded,
    Uncommitted(WorthQueryApplicationUncommitted),
}

/// Reusable authenticated session over a [`WorthQueryApplicationHome`].
///
/// Construct via [`WorthQueryApplicationHome::session`] (or
/// [`WorthQueryApplicationHome::local_session`] for a self-renewing local
/// session). Every call opens a fresh [`WorthQueryRequestScope`], enforces
/// this session's [`ExecutionRequestPolicy`], and re-admits authority on the
/// configured branch with explicit bounded defaults.
pub struct WorthQueryHostSession<'home, Schema: ApplicationSchema, Program> {
    pub(crate) home: SessionHome<'home, Schema, Program>,
    settings: SessionSettings<Schema>,
}

impl<Schema: ApplicationSchema, Program> Clone for WorthQueryHostSession<'_, Schema, Program> {
    fn clone(&self) -> Self {
        Self {
            home: self.home,
            settings: self.settings.clone(),
        }
    }
}

impl<Schema: ApplicationSchema, Program> WorthQueryApplicationHome<Schema, Program> {
    /// Creates a reusable authenticated Host session bound to this Home's
    /// current active branch and explicit bounded execution defaults.
    pub fn session<'home>(
        &'home self,
        principal: impl Borrow<WorthQueryAuthenticatedExternalPrincipal<Schema>>,
    ) -> WorthQueryHostSession<'home, Schema, Program> {
        let policy =
            lease::default_session_policy(self.graph_runtime().installed_execution_policy());
        WorthQueryHostSession {
            home: SessionHome::of_home(self),
            settings: SessionSettings::new(
                principal.borrow().clone(),
                self.active_branch(),
                policy,
            ),
        }
    }
}

impl<'home, Schema: ApplicationSchema, Program> WorthQueryHostSession<'home, Schema, Program> {
    /// The Home this session borrows, or an owned session lends for one call.
    pub(crate) const fn home(&self) -> Option<&'home WorthQueryApplicationHome<Schema, Program>> {
        self.home.home()
    }

    pub const fn branch(&self) -> WorthQueryProductBranch {
        self.settings.branch
    }

    pub const fn policy(&self) -> ExecutionRequestPolicy {
        self.settings.policy
    }

    pub const fn clock(&self) -> &WorthQueryAdmissionClock {
        &self.settings.clock
    }

    /// The proof this session was created with. A renewing session's
    /// operations act under its latest renewed proof instead.
    pub const fn principal(&self) -> &WorthQueryAuthenticatedExternalPrincipal<Schema> {
        &self.settings.principal
    }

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

    pub(crate) fn for_branch(&self, branch: WorthQueryProductBranch) -> Self {
        self.clone().on_branch(branch)
    }

    /// Constructs a fresh request scope for one operation.
    pub fn fresh_scope(&self) -> WorthQueryRequestScope {
        WorthQueryRequestScope::new(
            self.settings.deadline,
            self.settings
                .cancellation
                .clone()
                .unwrap_or_else(|| WorthQueryCancellationSource::new().token()),
            self.settings.clock.clone(),
        )
    }

    /// Borrows a fresh [`WorthQueryApplicationRequest`] bound to this session's
    /// Home, creation proof, and target branch.
    pub fn request<'a>(
        &'a self,
        scope: &'a WorthQueryRequestScope,
    ) -> WorthQueryApplicationRequest<'home, 'a, 'a, Schema> {
        self.request_as(&self.settings.principal, scope)
    }

    /// A request acting under `principal` (see [`Self::call_principal`]).
    pub(crate) fn request_as<'a>(
        &self,
        principal: &'a WorthQueryAuthenticatedExternalPrincipal<Schema>,
        scope: &'a WorthQueryRequestScope,
    ) -> WorthQueryApplicationRequest<'home, 'a, 'a, Schema> {
        self.home
            .graph_runtime()
            .request(principal, scope)
            .on_branch(self.settings.branch)
    }

    pub(crate) fn open_lease(
        &self,
        scope: &WorthQueryRequestScope,
    ) -> Result<ExecutionResourceLease<'home>, WorthQueryAdvancementDenial> {
        let lease =
            lease::open_policy_lease(self.home.graph_runtime(), self.settings.policy, scope)?;
        Ok(match &self.settings.work_ledger {
            Some(ledger) => lease.with_work_ledger(Arc::clone(ledger)),
            None => lease,
        })
    }

    pub(crate) fn with_funded_advancement<R>(
        &self,
        scope: &WorthQueryRequestScope,
        body: impl for<'scope> FnOnce(WorthQueryAdvancementPhase<'scope>) -> R,
    ) -> Result<R, WorthQueryAdvancementDenial> {
        let lease = self.open_lease(scope)?;
        let allocation = ExecutionAllocationPolicy::Execution(&lease);
        let graph = self.home.graph_runtime();
        graph.with_funded_application_advancement(scope, allocation, body)
    }
}

worth_query_admission::query_denial_report!(
    impl [DomainDenial: worth_execution::report::Reportable]
    WorthQuerySessionRunDenial<DomainDenial>,
    "query.host.session.run", "The session could not complete the operation.",
    match {
        Self::Request(cause) => (from cause),
        Self::DomainDenied(cause) => (from cause),
        Self::Uncommitted(cause) => (from cause),
        Self::AlreadyCommitted(_) | Self::RecoveredCommitted(_) | Self::IdempotencyIntentDrift => (Conflict),
        Self::AutoIdempotencyKeysExhausted => (Exhausted),
        Self::Cancelled => (Cancelled),
        Self::DeadlineExceeded => (DeadlineElapsed),
    }
);
