use crate::application_home::branch_catalog::HomeUndoStepLabel;
use std::{
    num::NonZeroUsize,
    sync::{Arc, Mutex},
    time::Instant,
};

use super::UndoDenial;

use worth_foundational::facade::ExecutionRequestPolicy;
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAdmissionClock, WorthQueryAuthenticatedExternalPrincipal, WorthQueryCancellationToken,
};
use worth_query_execution::facade::product::WorthQueryProductBranch;

/// Everything a session decides besides the Home it reaches: shared verbatim
/// by a borrowed session and the per-call sessions of an owned one.
pub(super) struct SessionSettings<Schema> {
    pub(super) admission_cache:
        Arc<worth_query_publication::facade::host_integration::WarmSessionAdmissionCache>,
    pub(super) observed_write: Option<super::transaction_tap::ObservedWrite>,
    pub(super) step_label: Option<Arc<Mutex<Option<HomeUndoStepLabel>>>>,
    pub(super) principal: WorthQueryAuthenticatedExternalPrincipal<Schema>,
    pub(super) renewal: Option<std::sync::Arc<super::renewal::RenewingPrincipal<Schema>>>,
    pub(super) branch: WorthQueryProductBranch,
    pub(super) sandboxed_environment: bool,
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
    pub(super) fn set_step_label(&mut self, label: String) -> Result<(), UndoDenial> {
        let label = HomeUndoStepLabel::new(label).map_err(|_| UndoDenial::InvalidLabel)?;
        self.step_label = Some(Arc::new(Mutex::new(Some(label))));
        Ok(())
    }

    pub(super) fn take_step_label(&self) -> Option<HomeUndoStepLabel> {
        self.step_label
            .as_ref()?
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }

    pub(super) fn new(
        principal: WorthQueryAuthenticatedExternalPrincipal<Schema>,
        branch: WorthQueryProductBranch,
        policy: ExecutionRequestPolicy,
    ) -> Self {
        Self {
            admission_cache: Arc::default(),
            observed_write: None,
            step_label: None,
            clock: principal.clock().clone(),
            principal,
            renewal: None,
            branch,
            sandboxed_environment: false,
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
            admission_cache: Arc::clone(&self.admission_cache),
            observed_write: self.observed_write.clone(),
            step_label: self.step_label.clone(),
            principal: self.principal.clone(),
            renewal: self.renewal.clone(),
            branch: self.branch,
            sandboxed_environment: self.sandboxed_environment,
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

impl<Schema: worth_query_declaration::facade::application_schema::ApplicationSchema, Program>
    super::WorthQueryHostSession<'_, Schema, Program>
{
    /// Names the next new commit made through this session or its clones.
    /// Refused and already committed attempts leave the label available.
    ///
    /// ```compile_fail,E0432
    /// use worth_query_host::facade::undo::LabeledSession;
    /// ```
    /// ```compile_fail,E0432
    /// use worth_query_host::facade::undo::OwnedLabeledSession;
    /// ```
    /// ```compile_fail,E0432
    /// use worth_query_host::facade::undo::LabeledSessionWorkflows;
    /// ```
    /// ```compile_fail,E0432
    /// use worth_query_host::facade::undo::OwnedLabeledSessionWorkflows;
    /// ```
    pub fn with_step_label(&self, label: impl Into<String>) -> Result<Self, UndoDenial> {
        let mut session = self.clone();
        session.settings.set_step_label(label.into())?;
        Ok(session)
    }
}
