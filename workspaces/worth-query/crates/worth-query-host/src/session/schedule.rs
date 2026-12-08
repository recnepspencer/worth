//! Scheduled wakes and funded catch-up on the Session's selected product.

use worth_execution::{
    report::{Disposition::Retry, RetryHint},
    ExecutionRequest, MonotonicDeadline,
};
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::{
    application_contribution::{
        WorthQueryAdvancementDenial, WorthQueryApplicationConditionalBinding,
        WorthQueryManagedComputationResourceDenial,
    },
    primary_graph::{
        WorthQueryConditionalClockHandle, WorthQueryConditionalClockObservationDenial,
        WorthQueryConditionalClockObservationPort, WorthQueryPrimaryGraphApplicationRuntime,
        WorthQueryProductBranchAdmissionDenial,
    },
};
use worth_query_installation::facade::{WorthQueryClockCoordinate, WorthQueryNamedClock};

use super::WorthQueryHostSession;
use crate::temporal_contribution::{
    pump_until, WorthQueryDesktopClockHandle, WorthQueryDesktopTemporalHomeBinding,
    WorthQueryTemporalCatchUpDenial, WorthQueryTemporalCatchUpPolicy,
    WorthQueryTemporalCatchUpReport,
};

pub(crate) type BindingClock<Schema, Binding> =
    <<Binding as WorthQueryApplicationConditionalBinding<Schema>>::Installed as WorthQueryDesktopTemporalHomeBinding<Schema>>::Clock;

pub struct SessionSchedule<'call, 'home, Schema: ApplicationSchema, Program> {
    session: &'call WorthQueryHostSession<'home, Schema, Program>,
}

#[derive(Debug)]
pub enum SessionScheduleDenial {
    Execution(WorthQueryAdvancementDenial),
    Branch(WorthQueryProductBranchAdmissionDenial),
    Clock(WorthQueryConditionalClockObservationDenial),
    AuthenticationExpired,
    ForeignPrincipal,
    TemporalBindingNotInstalled,
    /// The clock is the Home's. A fork advances only its own.
    ForkBranch,
    CatchUp(WorthQueryTemporalCatchUpDenial),
}

worth_query_admission::query_denial_report!(
    SessionScheduleDenial, "query.host.schedule", "The Session could not access the schedule.",
    match {
        Self::Execution(cause) => (from cause),
        Self::Branch(cause) => (from cause),
        Self::Clock(cause) => (from cause),
        Self::AuthenticationExpired => (Authorization, Retry(RetryHint::WithFreshAuthority)),
        Self::ForeignPrincipal => (Authorization),
        Self::TemporalBindingNotInstalled => (NotFound),
        Self::ForkBranch => (Authorization),
        Self::CatchUp(cause) => (from cause),
    }
);

impl<'home, Schema: ApplicationSchema, Program> WorthQueryHostSession<'home, Schema, Program> {
    pub fn schedule(&self) -> SessionSchedule<'_, 'home, Schema, Program> {
        SessionSchedule { session: self }
    }
}

impl<Schema: ApplicationSchema, Program> SessionSchedule<'_, '_, Schema, Program> {
    /// Reads the installed clock's next deadline on this Session's branch.
    /// Scheduled logical ticks have no timer. Ready wakes are due immediately.
    pub fn next_wake<Node, Clock: WorthQueryNamedClock>(
        &self,
        clock: &WorthQueryConditionalClockHandle<Schema, Node, Clock>,
    ) -> Result<Option<MonotonicDeadline>, SessionScheduleDenial> {
        self.with_conditional_clock(clock, |_, clock| clock.next_wake())
    }

    /// Admits this Session and lends its branch's installed clock once.
    pub(super) fn with_conditional_clock<Node, Clock, Output>(
        &self,
        clock: &WorthQueryConditionalClockHandle<Schema, Node, Clock>,
        body: impl FnOnce(
            &ExecutionRequest<'_, '_>,
            &WorthQueryConditionalClockObservationPort<'_, Schema, Node, Clock>,
        ) -> Output,
    ) -> Result<Output, SessionScheduleDenial> {
        let session = self.session;
        let graph = session.home.graph_runtime();
        let scope = session.fresh_scope();
        self.validate_session(graph, &scope)?;
        session
            .with_funded_advancement(&scope, |phase| {
                let execution = phase
                    .checked_execution_request_for(graph.product_runtime())
                    .map_err(SessionScheduleDenial::Execution)?;
                let selected = graph
                    .on_branch(session.branch())
                    .select(&phase)
                    .map_err(SessionScheduleDenial::Branch)?;
                let clock = selected
                    .conditional_clock(&execution, clock)
                    .map_err(SessionScheduleDenial::Clock)?;
                Ok(body(&execution, &clock))
            })
            .map_err(SessionScheduleDenial::Execution)?
    }

    /// Advances the Home-wide desktop clock for `Binding` to `now` under
    /// the caller-owned handle paired with that Home's installed clock. Due
    /// occurrences fire on `session.branch()` under the Session's execution
    /// policy, deadline, and cancellation token. The Session must have a
    /// current sign-in proof for this Home. The installed rule admits its
    /// operation principal for each occurrence.
    ///
    /// A stopped call reports committed progress and any occurrence refusal.
    /// Drop the report or drain its invalidation batches before retiring the Home.
    pub fn catch_up_until<Binding>(
        &self,
        clock_authority: &WorthQueryDesktopClockHandle<BindingClock<Schema, Binding>>,
        now: WorthQueryClockCoordinate<BindingClock<Schema, Binding>>,
        policy: WorthQueryTemporalCatchUpPolicy,
    ) -> Result<WorthQueryTemporalCatchUpReport<BindingClock<Schema, Binding>>, SessionScheduleDenial>
    where
        Binding: WorthQueryApplicationConditionalBinding<Schema>,
        Binding::Installed: WorthQueryDesktopTemporalHomeBinding<Schema>,
    {
        let session = self.session;
        let scope = session.fresh_scope();
        let graph = session.home.graph_runtime();
        self.validate_session(graph, &scope)?;
        let installed = graph
            .conditional::<Binding>()
            .ok_or(SessionScheduleDenial::TemporalBindingNotInstalled)?;
        // Resource funding is shared. Principal validity is checked at each step.
        let lease = session
            .open_lease(&scope)
            .map_err(SessionScheduleDenial::Execution)?;
        pump_until(
            graph,
            session.branch(),
            installed.as_ref(),
            clock_authority,
            now,
            &ExecutionRequest::leased(&lease),
            policy,
            || {
                if session.call_principal().is_expired() {
                    return Err(WorthQueryTemporalCatchUpDenial::AuthenticationExpired);
                }
                Ok(())
            },
            None::<&mut fn(_)>,
        )
        .map_err(|cause| match cause {
            WorthQueryTemporalCatchUpDenial::SharedForkSignalBasis => {
                SessionScheduleDenial::ForkBranch
            }
            WorthQueryTemporalCatchUpDenial::AuthenticationExpired => {
                SessionScheduleDenial::AuthenticationExpired
            }
            cause => SessionScheduleDenial::CatchUp(cause),
        })
    }

    fn validate_session(
        &self,
        graph: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        scope: &WorthQueryRequestScope,
    ) -> Result<(), SessionScheduleDenial> {
        let principal = self.session.call_principal();
        let clock = graph.runtime_clock().admission_clock();
        if principal.binding_identity() != &graph.installed_schema().binding_identity()
            || !clock.same_clock(principal.clock())
        {
            return Err(SessionScheduleDenial::ForeignPrincipal);
        }
        if principal.is_expired() {
            return Err(SessionScheduleDenial::AuthenticationExpired);
        }
        if !clock.same_clock(scope.clock()) {
            return Err(SessionScheduleDenial::Execution(
                WorthQueryAdvancementDenial::Resource(
                    WorthQueryManagedComputationResourceDenial::ForeignAdmissionClock,
                ),
            ));
        }
        Ok(())
    }

    /// Reads the next wake for an installed desktop temporal binding on this
    /// Session's branch. A logical wake retains the external clock's own
    /// coordinate. Returns `None` when the binding has no timed work.
    pub fn next_wake_for<Binding>(
        &self,
    ) -> Result<Option<SessionScheduleWake<BindingClock<Schema, Binding>>>, SessionScheduleDenial>
    where
        Binding: WorthQueryApplicationConditionalBinding<Schema>,
        Binding::Installed: WorthQueryDesktopTemporalHomeBinding<Schema>,
    {
        let installed = self
            .session
            .home
            .graph_runtime()
            .conditional::<Binding>()
            .ok_or(SessionScheduleDenial::TemporalBindingNotInstalled)?;
        self.with_conditional_clock(installed.clock_handle(), |_, clock| {
            clock
                .next_wake()
                .map(SessionScheduleWake::Timer)
                .or_else(|| clock.next_wake_tick().map(SessionScheduleWake::Logical))
        })
    }
}

/// The next pending wake on an installed schedule's selected branch.
pub enum SessionScheduleWake<Clock> {
    /// A host deadline, including a wake already ready to run.
    Timer(MonotonicDeadline),
    /// A tick on the operator's external clock timeline. The operator maps
    /// it to a timer using that clock's configured origin.
    Logical(WorthQueryClockCoordinate<Clock>),
}
