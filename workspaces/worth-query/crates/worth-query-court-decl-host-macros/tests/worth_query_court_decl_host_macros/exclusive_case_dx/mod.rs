//! An inline exclusive enum seeds, writes, edits and projects as one value, and
//! a fragment view removes, unlinks and deletes under installed access.
mod case_subset_court;
mod corrupt_court;
mod exclusivity;
mod exclusivity_court;
mod faces;
mod inspection_court;
mod kind;
mod kind_court;
mod note;
mod note_court;
mod owned_snapshot_court;
mod program;
mod projection_court;
mod retirement;
mod retirement_court;
mod schema;
mod seed_court;
mod seed_refusal_court;
mod style_delta;
mod style_delta_court;

use program::SketchProgram;
use std::path::PathBuf;
use worth_query_host::{
    facade::{
        admission::authenticated_principal::WorthQueryAdmissionClock,
        application_entry::WorthQueryApplicationRequestMutationDenial as Request,
        primary_graph::{
            FragmentDenial, HandlerExecutionDenial, HandlerFailure, MutationHandlerExecutionDenial,
            WorthQueryApplicationAttemptDenial, WorthQueryOperationBodyDenial,
        },
        WorthQueryHomeCloseOptions, WorthQuerySessionRunDenial,
    },
    Home, Session,
};

type Failure = HandlerFailure<WorthQueryOperationBodyDenial>;
type RunDenial = WorthQuerySessionRunDenial<WorthQueryOperationBodyDenial>;

fn execution(cause: impl std::error::Error + Send + Sync + 'static) -> Failure {
    HandlerFailure::Execution(HandlerExecutionDenial::new(cause))
}

/// Where a Home keeps its commits.
#[derive(Clone, Copy, Debug)]
enum Store {
    Memory,
    Directory,
}

struct Sketch {
    home: Home<SketchProgram>,
    clock: WorthQueryAdmissionClock,
    path: Option<PathBuf>,
}

impl Sketch {
    fn open() -> Self {
        Self::open_in(Store::Memory, "memory")
    }

    fn open_in(store: Store, label: &str) -> Self {
        let clock = WorthQueryAdmissionClock::system();
        let path = matches!(store, Store::Directory).then(|| {
            let mut path =
                PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("exclusive-case-{label}"));
            path.set_extension(std::process::id().to_string());
            let _ = std::fs::remove_dir_all(&path);
            path
        });
        let home = program::open(&clock, path.as_deref());
        Self { home, clock, path }
    }

    /// A Directory Home closes and reopens over its files; Memory stays open.
    fn reopen(self) -> Self {
        let Some(path) = self.path else {
            return self;
        };
        self.home
            .close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .unwrap_or_else(|_| panic!("the sketch Home closes"))
            .reclaim();
        let home = program::open(&self.clock, Some(&path));
        Self {
            home,
            clock: self.clock,
            path: Some(path),
        }
    }

    fn session(&self) -> Session<'_, SketchProgram> {
        self.home
            .local_session(program::local_owner(), &self.clock)
            .expect("the owner opens a local session")
    }
}

/// The fragment refusal a handler returned, with its own typed cause.
fn fragment_denial(denial: &RunDenial) -> &FragmentDenial {
    let WorthQuerySessionRunDenial::Request(request_denial) = denial else {
        panic!("a handler refusal: {denial:?}");
    };
    let Request::Handler(MutationHandlerExecutionDenial::Handler(cause)) = request_denial.as_ref()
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
