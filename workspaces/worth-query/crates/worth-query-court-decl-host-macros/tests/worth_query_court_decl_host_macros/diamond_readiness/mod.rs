//! One width gives a sheet its area and its perimeter, and the readiness of each
//! producer joins both: a diamond one commit moves at both branches.
mod courts;
mod cut;
mod panel;
mod producer;
mod program;
mod readiness;
mod schema;

use program::{PanelHome, PanelProgram};
use schema::PanelSchema;
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock,
    primary_graph::{HandlerExecutionDenial, HandlerFailure, WorthQueryOperationBodyDenial},
    WorthQueryHostSession,
};

type Failure = HandlerFailure<WorthQueryOperationBodyDenial>;

fn execution(cause: impl std::error::Error + Send + Sync + 'static) -> Failure {
    HandlerFailure::Execution(HandlerExecutionDenial::new(cause))
}

type Session<'home> = WorthQueryHostSession<'home, PanelSchema, PanelProgram>;

struct Workshop {
    home: PanelHome,
    clock: WorthQueryAdmissionClock,
}

impl Workshop {
    fn open() -> Self {
        let clock = WorthQueryAdmissionClock::system();
        let home = program::open(&clock);
        Self { home, clock }
    }

    fn session(&self) -> Session<'_> {
        self.home
            .local_session(program::local_owner(), &self.clock)
            .expect("the owner opens a local session")
    }
}
