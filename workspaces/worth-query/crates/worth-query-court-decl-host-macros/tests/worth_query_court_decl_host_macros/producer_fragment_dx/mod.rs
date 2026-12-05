//! A producer reads its sketch through a fragment view on both of its read-only
//! doors: the capture it publishes from, and its previous publication.
mod branch_governance;
mod capture_court;
mod co_ownership_court;
mod create_sketch;
mod decision;
mod directory_reopen;
mod element;
mod operation;
mod outline_link;
mod predecessor_court;
mod probe;
mod producer;
mod program;
mod reading;
mod retirement;
mod retirement_court;
mod schema;
mod successor_court;

use element::{Draw, SolveElement, Solved, Stamp};
use program::{OutlineTree, SketchProgram};
use schema::{OutlineView, ReadOutline, SketchSchema};
use std::{cell::Cell, path::PathBuf};
use worth_query_host::{
    facade::{
        admission::authenticated_principal::WorthQueryAdmissionClock,
        application_entry::{
            WorthQueryEditEnvelopeExecutionDenial, WorthQueryEditEnvelopeOutcome as Outcome,
            WorthQueryRuntimeEditEnvelope,
        },
        primary_graph::{
            HandlerExecutionDenial, HandlerFailure,
            WorthQueryApplicationCommitDenialKind as DenialKind, WorthQueryApplicationUncommitted,
            WorthQueryOperationBodyDenial,
        },
        WorthQueryHomeCloseOptions,
    },
    Home, Session,
};

type Failure = HandlerFailure<WorthQueryOperationBodyDenial>;
type Stages<'a, 'program> =
    WorthQueryRuntimeEditEnvelope<'a, 'program, SketchSchema, SketchProgram, u64>;
type Ended = Result<Outcome, WorthQueryEditEnvelopeExecutionDenial>;

fn execution(cause: impl std::error::Error + Send + Sync + 'static) -> Failure {
    HandlerFailure::Execution(HandlerExecutionDenial::new(cause))
}

/// Where a Home keeps its commits.
#[derive(Clone, Copy, Debug)]
enum Store {
    Memory,
    Directory,
}

/// The sketch every court draws on.
const SKETCH: u64 = 1;

struct Sketches {
    home: Home<SketchProgram>,
    clock: WorthQueryAdmissionClock,
    path: Option<PathBuf>,
    edits: Cell<u64>,
}

impl Sketches {
    fn open(store: Store, label: &str) -> Self {
        let clock = WorthQueryAdmissionClock::system();
        let path = matches!(store, Store::Directory).then(|| {
            let mut path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
                .join(format!("producer-fragment-{label}"));
            path.set_extension(std::process::id().to_string());
            let _ = std::fs::remove_dir_all(&path);
            path
        });
        let home = program::open(&clock, path.as_deref());
        Self {
            home,
            clock,
            path,
            edits: Cell::new(0),
        }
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
            edits: self.edits,
        }
    }

    fn session(&self) -> Session<'_, SketchProgram> {
        self.home
            .local_session(program::local_owner(), &self.clock)
            .expect("the owner opens a local session")
    }

    /// Runs one edit and every outline it requires, whole or not at all.
    fn edit(&self, author: impl FnOnce(&mut Stages<'_, '_>)) -> Ended {
        let key = self.edits.get() + 1;
        self.edits.set(key);
        self.session()
            .batch()
            .ordered()
            .run(key, |draft| {
                author(draft);
                Ok::<(), std::convert::Infallible>(())
            })
            .map(Result::unwrap)
    }

    fn draw(&self, keys: &[&str]) {
        let keys = keys.iter().map(|key| (*key).to_owned()).collect();
        let sketch = SKETCH;
        assert_committed(self.edit(|edit| {
            edit.push_stage::<OutlineTree, _>(Draw { sketch, keys });
        }));
    }

    fn try_solve(&self, key: &str, solved: Solved) -> Ended {
        let (sketch, key) = (SKETCH, key.to_owned());
        self.edit(|edit| {
            edit.push_stage::<OutlineTree, _>(SolveElement {
                sketch,
                key,
                solved,
                expected_outline_runs: None,
            });
        })
    }

    fn solve(&self, key: &str, solved: Solved) {
        assert_committed(self.try_solve(key, solved));
    }

    fn stamp(&self, stamp: u64) {
        let sketch = SKETCH;
        assert_committed(self.edit(|edit| {
            edit.push_stage::<OutlineTree, _>(Stamp { sketch, stamp });
        }));
    }

    /// The published outline, once the first run has created it.
    fn outline(&self) -> Option<OutlineView> {
        let mut rows = self
            .session()
            .query(ReadOutline { sketch: SKETCH })
            .expect("the owner reads the outline");
        assert!(rows.len() <= 1);
        rows.pop()
    }
}

fn constrained(certificate: &str) -> Solved {
    Solved::Constrained(certificate.as_bytes().to_vec())
}

fn assert_committed(ended: Ended) {
    assert!(matches!(ended, Ok(Outcome::Committed(_))), "{ended:?}");
}

/// The required producer refused, and with it the whole edit.
fn assert_refused(ended: Ended) {
    let Ok(Outcome::Uncommitted(WorthQueryApplicationUncommitted::Denied(denial))) = &ended else {
        panic!("{ended:?}");
    };
    assert_eq!(denial.kind(), DenialKind::ProviderRejected, "{ended:?}");
    assert!(denial.coupled_producer_denial().is_some(), "{ended:?}");
}
