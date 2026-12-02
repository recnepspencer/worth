//! Owned children read through a fragment view: found by owner-scoped key or
//! listed in canonical order, targeted for writing, and refused by kind.
mod element;
mod ordered_batch_court;
mod ordering_court;
mod precision_court;
mod probe;
mod program;
mod reads;
mod refusal_court;
mod schema;
mod write_court;

use element::{Draw, Rename, RetireSketch, SolveElement};
use program::SketchProgram;
use reads::{CountElements, Found, InspectElement, ListElements, Listed};
use std::path::PathBuf;
use worth_query_host::{
    facade::{
        admission::authenticated_principal::WorthQueryAdmissionClock,
        primary_graph::{HandlerExecutionDenial, HandlerFailure, WorthQueryOperationBodyDenial},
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
                PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("owned-view-{label}"));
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

    fn draw(&self, sketch: u64, keys: &[&str]) {
        let keys = keys.iter().map(|key| (*key).to_owned()).collect();
        self.session()
            .run(Draw { sketch, keys })
            .unwrap_or_else(|denial| panic!("the elements are drawn: {denial:?}"));
    }

    fn rename(&self, sketch: u64, from: &str, to: &str, degree: u64) {
        self.session()
            .run(Rename {
                sketch,
                from: from.to_owned(),
                to: to.to_owned(),
                degree,
            })
            .unwrap_or_else(|denial| panic!("the element is renamed: {denial:?}"));
    }

    fn solve(&self, sketch: u64, key: &str, certificate: &[u8]) -> Result<(), RunDenial> {
        self.session()
            .run(SolveElement {
                sketch,
                key: key.to_owned(),
                certificate: certificate.to_vec(),
            })
            .map(drop)
    }

    fn inspect(&self, sketch: u64, key: &str) -> Found {
        self.session()
            .run(InspectElement {
                sketch,
                key: key.to_owned(),
            })
            .unwrap_or_else(|denial| panic!("the owner reads the element: {denial:?}"))
            .into_result()
    }

    fn list(&self, sketch: u64) -> Listed {
        self.session()
            .run(ListElements { sketch })
            .unwrap_or_else(|denial| panic!("the owner lists the elements: {denial:?}"))
            .into_result()
    }

    fn retire_sketch(&self, sketch: u64) -> Result<(), RunDenial> {
        self.session().run(RetireSketch { sketch }).map(drop)
    }

    fn count_elements(&self, key: &str) -> u64 {
        self.session()
            .run(CountElements {
                owner: 1,
                key: key.to_owned(),
            })
            .unwrap_or_else(|denial| panic!("the owner counts elements: {denial:?}"))
            .into_result()
    }
}
