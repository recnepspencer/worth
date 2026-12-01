//! A coupled producer pair, its feature and its derived relations are declared
//! through their derives alone and run end to end.
mod branch_court;
mod courts;
mod cut;
mod panel;
mod producer;
mod program;
mod schema;
mod standalone_operation;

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

    fn session(&self) -> WorthQueryHostSession<'_, PanelSchema, PanelProgram> {
        self.home
            .local_session(program::local_owner(), &self.clock)
            .expect("the owner opens a local session")
    }
}
