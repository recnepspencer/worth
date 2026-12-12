//! Diagnostics: the transactions the front door published, handed to each
//! subscriber as they land. The home retains none, so no subscriber's view
//! depends on how many others' transactions came between two of its own.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::CommitKind;
use worth_value::Timestamp;

use crate::Error;

/// What kind of movement a transaction was.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransactionKind {
    Action,
    Undo,
    Redo,
    Checkout,
    Merge,
    CherryPick,
    Revert,
    GestureAdopt,
    ProgramTransition,
}

/// The front-door movement a commit of `kind` records: a commit is a
/// batch unless the spine made it as a merge, replay, adoption or
/// transition. Undo, redo and checkout move a branch without a commit.
impl From<CommitKind> for TransactionKind {
    fn from(kind: CommitKind) -> Self {
        match kind {
            CommitKind::Merge => TransactionKind::Merge,
            CommitKind::CherryPick => TransactionKind::CherryPick,
            CommitKind::Revert => TransactionKind::Revert,
            CommitKind::GestureAdopt => TransactionKind::GestureAdopt,
            CommitKind::ProgramTransition => TransactionKind::ProgramTransition,
            CommitKind::Root | CommitKind::User | CommitKind::Reconcile => TransactionKind::Action,
        }
    }
}

/// One published transaction.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TransactionEvent {
    pub kind: TransactionKind,
    pub branch: BranchId,
    pub commit: Option<CommitId>,
    pub actor: Option<EntityId>,
    /// The WAL position; `0` when nothing was written.
    pub lsn: u64,
    /// The home's clock when it was announced, if the clock answered.
    pub at: Option<Timestamp>,
}

type Sink = Arc<dyn Fn(&TransactionEvent) + Send + Sync>;

/// Who is told of the home's transactions.
#[derive(Default)]
pub(crate) struct TransactionLog {
    sinks: BTreeMap<u64, Sink>,
    next: u64,
}

impl TransactionLog {
    pub(crate) fn sinks(&self) -> Vec<Sink> {
        self.sinks.values().cloned().collect()
    }
}

/// The home's diagnostic feeds.
pub struct Diagnostics {
    log: Arc<Mutex<TransactionLog>>,
}

impl Diagnostics {
    pub(crate) fn new(log: Arc<Mutex<TransactionLog>>) -> Self {
        Self { log }
    }

    /// Calls `sink` with every transaction published from now on, until
    /// the returned watch is dropped. It runs on the thread that landed
    /// the transaction, before that call returns, and should only record.
    /// The feed is home-wide: disclose an event through a session before
    /// showing it.
    pub fn on_transaction(
        &self,
        sink: impl Fn(&TransactionEvent) + Send + Sync + 'static,
    ) -> Result<TransactionWatch, Error> {
        let mut log = self.log.lock()?;
        let id = log.next;
        log.next += 1;
        log.sinks.insert(id, Arc::new(sink));
        Ok(TransactionWatch {
            log: self.log.clone(),
            id,
        })
    }
}

/// Keeps one [`Diagnostics::on_transaction`] sink subscribed.
pub struct TransactionWatch {
    log: Arc<Mutex<TransactionLog>>,
    id: u64,
}

impl Drop for TransactionWatch {
    fn drop(&mut self) {
        let removed = self
            .log
            .lock()
            .ok()
            .and_then(|mut log| log.sinks.remove(&self.id));
        // Dropped unlocked: the sink may own what holds another watch.
        drop(removed);
    }
}
