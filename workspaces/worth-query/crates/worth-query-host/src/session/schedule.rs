//! Scheduled wakes and funded catch-up on the Session's selected product.

use worth_execution::{ExecutionRequest, MonotonicDeadline};
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::{
    application_contribution::{
        WorthQueryAdvancementDenial, WorthQueryApplicationConditionalBinding,
    },
    primary_graph::{
        WorthQueryConditionalClockHandle, WorthQueryConditionalClockObservationDenial,
        WorthQueryProductBranchAdmissionDenial,
    },
};
use worth_query_installation::facade::{WorthQueryClockCoordinate, WorthQueryNamedClock};

use super::WorthQueryHostSession;
use crate::refusal_summary::{
    WorthQueryRefusalCategory, WorthQueryRefusalSummary, WorthQueryUserFacingRefusal,
};
use crate::temporal_contribution::{
    pump_temporal_catch_up_until, WorthQueryDesktopTemporalHomeBinding,
    WorthQueryTemporalCatchUpDenial, WorthQueryTemporalCatchUpPolicy,
    WorthQueryTemporalCatchUpReport,
};

type BindingClock<Schema, Binding> =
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
    CatchUp(WorthQueryTemporalCatchUpDenial),
}

worth_query_admission::query_denial_report!(
    SessionScheduleDenial, "query.host.schedule", "The Session could not access the schedule.",
    match {
        Self::Execution(cause) => (from cause),
        Self::Branch(cause) => (from cause),
        Self::Clock(cause) => (from cause),
        Self::AuthenticationExpired | Self::ForeignPrincipal => (Authorization),
        Self::TemporalBindingNotInstalled => (NotFound),
        Self::CatchUp(cause) => (from cause),
    }
);

impl WorthQueryUserFacingRefusal for SessionScheduleDenial {
    fn user_summary(&self) -> WorthQueryRefusalSummary {
        use WorthQueryRefusalCategory as Category;
        match self {
            Self::Execution(cause) => cause.user_summary(),
            Self::CatchUp(cause) => cause.user_summary(),
            Self::AuthenticationExpired => WorthQueryRefusalSummary::of(Category::SessionExpired),
            Self::ForeignPrincipal => WorthQueryRefusalSummary::of(Category::PermissionDenied),
            Self::TemporalBindingNotInstalled => WorthQueryRefusalSummary::of(Category::NotFound),
            Self::Branch(_) | Self::Clock(_) => WorthQueryRefusalSummary::of(Category::Unavailable),
        }
    }
}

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
        let session = self.session;
        let graph = session.home.graph_runtime();
        let scope = session.fresh_scope();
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
                Ok(clock.next_wake())
            })
            .map_err(SessionScheduleDenial::Execution)?
    }

    /// Advances the installed desktop clock for `Binding` to `now` and fires
    /// due occurrences on this Session's branch under its execution policy,
    /// deadline, and cancellation token. The Session must have a current
    /// sign-in proof for this Home. The installed rule admits its operation
    /// principal for each occurrence.
    ///
    /// A stopped call reports committed progress and any occurrence refusal.
    /// Drop the report or drain its invalidation batches before retiring the Home.
    pub fn catch_up_until<Binding>(
        &self,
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
        let principal = session.call_principal();
        if principal.binding_identity() != &graph.installed_schema().binding_identity() {
            return Err(SessionScheduleDenial::ForeignPrincipal);
        }
        if principal.is_expired() {
            return Err(SessionScheduleDenial::AuthenticationExpired);
        }
        let installed = graph
            .conditional::<Binding>()
            .ok_or(SessionScheduleDenial::TemporalBindingNotInstalled)?;
        // The pump opens each advancement under this one lease.
        let lease = session
            .open_lease(&scope)
            .map_err(SessionScheduleDenial::Execution)?;
        pump_temporal_catch_up_until(
            graph,
            session.branch(),
            installed.as_ref(),
            installed.desktop_clock(),
            now,
            &ExecutionRequest::leased(&lease),
            policy,
        )
        .map_err(SessionScheduleDenial::CatchUp)
    }
}
