//! Scheduled wakes on an installed clock, selected at the Session's product.

use worth_execution::MonotonicDeadline;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::{
    application_contribution::WorthQueryAdvancementDenial,
    primary_graph::{
        WorthQueryConditionalClockHandle, WorthQueryConditionalClockObservationDenial,
        WorthQueryProductBranchAdmissionDenial,
    },
};
use worth_query_installation::facade::WorthQueryNamedClock;

use super::WorthQueryHostSession;

pub struct SessionSchedule<'call, 'home, Schema: ApplicationSchema, Program> {
    session: &'call WorthQueryHostSession<'home, Schema, Program>,
}

#[derive(Debug)]
pub enum SessionScheduleDenial {
    Execution(WorthQueryAdvancementDenial),
    Branch(WorthQueryProductBranchAdmissionDenial),
    Clock(WorthQueryConditionalClockObservationDenial),
}

worth_query_admission::query_denial_report!(
    SessionScheduleDenial, "query.host.schedule", "The Session could not read the next wake.",
    match {
        Self::Execution(cause) => (from cause),
        Self::Branch(cause) => (from cause),
        Self::Clock(cause) => (from cause),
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
}
