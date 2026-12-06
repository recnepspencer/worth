//! Store content authored through a fragment view: attached under its field's
//! write grant, carried by a whole row or a one-of case, read back through the
//! view, and published by the same commit in Memory and Directory Homes.
mod archive_content_court;
mod authority_court;
mod created_content_court;
mod merge_content_court;
mod program;
mod read_content_court;
mod read_only_content_court;
mod reading_court;
mod schema;
mod seed_court;
mod sketch;
mod solve_case_court;

use program::SketchProgram;
use schema::{ReadSketch, SketchView};
use sketch::{CreateSketch, InspectSketch, SketchContent, SolveInput};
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

struct Sketches {
    home: Home<SketchProgram>,
    clock: WorthQueryAdmissionClock,
    path: Option<PathBuf>,
}

impl Sketches {
    fn open(store: Store, label: &str) -> Self {
        let clock = WorthQueryAdmissionClock::system();
        let path = matches!(store, Store::Directory).then(|| {
            let mut path =
                PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("content-case-{label}"));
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

    fn create(&self, sketch: u64, outline: &[u8], solve: SolveInput) {
        self.session()
            .run(CreateSketch {
                drawing: program::DRAWING,
                sketch,
                outline: outline.to_vec(),
                solve,
            })
            .unwrap_or_else(|denial| panic!("the sketch is created: {denial:?}"));
    }

    fn content(&self, sketch: u64) -> SketchContent {
        self.session()
            .run(InspectSketch { sketch })
            .unwrap_or_else(|denial| panic!("the owner reads the content: {denial:?}"))
            .into_result()
    }

    fn view(&self, sketch: u64) -> SketchView {
        let mut rows = self
            .session()
            .query(ReadSketch { sketch })
            .expect("the owner reads the sketch");
        assert_eq!(rows.len(), 1);
        rows.remove(0)
    }
}

/// The write the installed operation access refused.
fn refused_fragment(denial: &RunDenial) -> &FragmentDenial {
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

fn refused_write(denial: &RunDenial) -> &WorthQueryApplicationAttemptDenial {
    match refused_fragment(denial) {
        FragmentDenial::Write(refusal) => refusal,
        _ => panic!("a refused write: {denial:?}"),
    }
}
