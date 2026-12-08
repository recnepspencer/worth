//! Personal workspace undo and redo through `session.undo()` and
//! `owned_session.undo()`, on each storage medium, over the stockroom program.
mod barrier_court;
mod batch_court;
mod close_court;
mod concurrency_court;
#[path = "../cost/workspace_undo.rs"]
mod cost;
mod crash_court;
mod disclosure_court;
mod fork_reopen;
mod gesture_head_court;
mod group_court;
mod linear_court;
mod named_gesture_court;
mod promotion_court;
mod shared_court;
mod signal_court;
mod snapshot_head_court;
mod tap_trace;
mod trace;
mod transaction_tap_court;

use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;
use worth_query_host::facade::storage::PhysicalReclaimBudget;
use worth_query_host::facade::undo::{UndoCursor, UndoDenial, UndoHeadToken, UndoMoveOutcome};
use worth_query_host::facade::{WorthQueryHomeCloseOptions, WorthQueryHostSession};

use crate::branch_merge_dx::program::{self, StockHome, StockProgram};
use crate::branch_merge_dx::schema::*;

type Session<'home> = WorthQueryHostSession<'home, StockSchema, StockProgram>;

/// A stockroom whose owner edits its one workspace, on one medium.
struct Desk {
    home: StockHome,
    clock: WorthQueryAdmissionClock,
    path: Option<PathBuf>,
}

/// Run `court` once on a Memory Home and once on a Directory Home.
fn on_each_medium(label: &str, court: impl Fn(Desk)) {
    court(Desk::open(None));
    court(Desk::open(Some(home_path(label))));
}

fn home_path(label: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("workspace-undo-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    path
}

/// A request funded for a checkpoint or a reclamation pass.
fn with_execution<T>(body: impl FnOnce(&worth_execution::ExecutionRequest<'_, '_>) -> T) -> T {
    let memory = worth_query_host::facade::WorthQueryApplicationHomeCheckpointLimits::default()
        .maintenance_memory_bytes()
        .get();
    let serial = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(Some(memory)),
        worth_execution::CancellationSource::new().token(),
        None,
    );
    body(&worth_execution::ExecutionRequest::serial(&serial))
}

impl Desk {
    fn open(path: Option<PathBuf>) -> Self {
        let clock = WorthQueryAdmissionClock::system();
        Self {
            home: program::open(path.as_deref(), &clock, 0),
            clock,
            path,
        }
    }

    /// Close a Directory Home and open what it recorded. A Memory Home has
    /// nothing to open again and is returned as it is.
    fn reopened(self) -> Self {
        let Some(path) = self.path else {
            return Self { path: None, ..self };
        };
        self.home
            .close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .expect("the Home closes");
        Self {
            home: program::open(Some(&path), &self.clock, 0),
            path: Some(path),
            clock: self.clock,
        }
    }

    fn durable(&self) -> bool {
        self.path.is_some()
    }

    /// Drop a Directory Home without closing it, as a process that died
    /// does, and open what it recorded.
    fn crashed(self) -> Self {
        let path = self.path.expect("only a Directory Home outlives a crash");
        drop(self.home);
        Self {
            home: program::open(Some(&path), &self.clock, 0),
            path: Some(path),
            clock: self.clock,
        }
    }

    fn session(&self) -> Session<'_> {
        self.session_of("owner")
    }

    fn session_of(&self, subject: &str) -> Session<'_> {
        let principal = program::principal(&self.home, &self.clock, subject);
        self.home.session(principal)
    }

    /// One labelled edit of `sku`: one undo step.
    fn labelled(&self, label: &str, sku: &str, edit: Edit) {
        let session = self.session();
        let labelled = session.with_step_label(label).expect("a step label");
        labelled
            .run(stock_edit(sku, edit))
            .unwrap_or_else(|denial| panic!("{label}: {denial:?}"));
    }

    fn on_hand(&self, sku: &str) -> i64 {
        let read = ReadItem {
            sku: sku.to_owned(),
        };
        let rows = self.session().query(read).expect("the item reads");
        rows.into_iter().next().expect("the item is there").on_hand
    }

    fn cursor(&self) -> UndoCursor {
        self.session().undo().cursor().expect("the cursor reads")
    }

    fn undo(&self, expected: UndoHeadToken) -> Result<UndoMoveOutcome, UndoDenial> {
        self.session().undo().undo(expected)
    }

    fn redo(&self, expected: UndoHeadToken) -> Result<UndoMoveOutcome, UndoDenial> {
        self.session().undo().redo(expected)
    }

    /// Undo once from the head, which must move.
    fn undone(&self) -> UndoMoveOutcome {
        let head = self.cursor().head;
        let moved = self.undo(head).expect("the step undoes");
        assert_eq!(moved.current_head.generation(), head.generation() + 1);
        moved
    }

    /// Redo once from the head, which must move.
    fn redone(&self) -> UndoMoveOutcome {
        let head = self.cursor().head;
        let moved = self.redo(head).expect("the step redoes");
        assert_eq!(moved.current_head.generation(), head.generation() + 1);
        moved
    }

    /// Live frontier pins of the Home's Store.
    fn pins(&self) -> usize {
        let pins = self.home.storage().frontier_pins().expect("a pin owner");
        with_execution(|execution| {
            let mut count = 0;
            let mut after = None;
            loop {
                let page = pins
                    .list(execution, after, NonZeroUsize::new(64).unwrap())
                    .expect("pins list");
                count += page.pins().len();
                match page.next_after() {
                    Some(next) => after = Some(next),
                    None => return count,
                }
            }
        })
    }

    /// Checkpoint and reclaim what the Store holds unpinned. Memory Homes
    /// keep nothing to reclaim.
    fn compact(&self) {
        if !self.durable() {
            return;
        }
        with_execution(|execution| {
            self.home
                .checkpoint(execution)
                .expect("the Home checkpoints");
            self.home
                .storage()
                .reclaim_within_budget(execution, PhysicalReclaimBudget::new(1024, 1 << 30))
                .expect("a reclamation pass");
        });
    }
}

/// An edit of `sku` whose edges no other edit names.
fn stock_edit(sku: &str, edit: Edit) -> EditStock {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    EditStock {
        sku: sku.to_owned(),
        by: NEXT.fetch_add(1, Ordering::Relaxed),
        edit,
    }
}

fn label(cursor: &UndoCursor) -> Option<&str> {
    cursor.current_label.as_deref()
}
