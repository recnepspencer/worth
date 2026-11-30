//! An inline exclusive enum writes, edits and projects as one value, and a
//! fragment view removes, unlinks and deletes under installed access.
mod corrupt_court;
mod kind;
mod kind_court;
mod note;
mod note_court;
mod program;
mod schema;

use program::SketchProgram;
use worth_query_host::{
    facade::{
        admission::authenticated_principal::WorthQueryAdmissionClock,
        application_entry::WorthQueryApplicationRequestMutationDenial as Request,
        primary_graph::{
            FragmentDenial, HandlerExecutionDenial, HandlerFailure, MutationHandlerExecutionDenial,
            WorthQueryApplicationAttemptDenial, WorthQueryOperationBodyDenial,
        },
        WorthQuerySessionRunDenial,
    },
    Home, Session,
};

type Failure = HandlerFailure<WorthQueryOperationBodyDenial>;
type RunDenial = WorthQuerySessionRunDenial<WorthQueryOperationBodyDenial>;

fn execution(cause: impl std::error::Error + Send + Sync + 'static) -> Failure {
    HandlerFailure::Execution(HandlerExecutionDenial::new(cause))
}

struct Sketch {
    home: Home<SketchProgram>,
    clock: WorthQueryAdmissionClock,
}

impl Sketch {
    fn open() -> Self {
        let clock = WorthQueryAdmissionClock::system();
        let home = program::open(&clock);
        Self { home, clock }
    }

    fn session(&self) -> Session<'_, SketchProgram> {
        self.home
            .local_session(program::local_owner(), &self.clock)
            .expect("the owner opens a local session")
    }
}

/// The fragment refusal a handler returned, with its own typed cause.
fn fragment_denial(denial: &RunDenial) -> &FragmentDenial {
    let WorthQuerySessionRunDenial::Request(Request::Handler(
        MutationHandlerExecutionDenial::Handler(cause),
    )) = denial
    else {
        panic!("a handler refusal: {denial:?}");
    };
    std::error::Error::source(cause)
        .and_then(|cause| cause.downcast_ref())
        .unwrap_or_else(|| panic!("a fragment refusal: {denial:?}"))
}

/// The write the installed operation access refused.
fn refused_write(denial: &RunDenial) -> &WorthQueryApplicationAttemptDenial {
    match fragment_denial(denial) {
        FragmentDenial::Write(refusal) => refusal,
        other => panic!("a refused write: {other:?}"),
    }
}
