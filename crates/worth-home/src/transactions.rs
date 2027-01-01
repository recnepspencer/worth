//! Transaction events follow the installed log prefix, including home-only writes.
use crate::Home;
use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::{CommitKind, Move, RefOp, RootDelta, Validity};

/// What kind of movement a transaction was.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransactionKind {
    Action,
    Undo,
    Redo,
    Reconcile,
    Merge,
    CherryPick,
    Revert,
    GestureAdopt,
    ProgramTransition,
}

/// The front-door movement a commit of `kind` records: a commit is a
/// batch unless the spine made it as a merge, replay, adoption or
/// transition. Undo and redo move a branch without a commit.
impl From<CommitKind> for TransactionKind {
    fn from(kind: CommitKind) -> Self {
        match kind {
            CommitKind::Reconcile => Self::Reconcile,
            CommitKind::Merge => TransactionKind::Merge,
            CommitKind::CherryPick => TransactionKind::CherryPick,
            CommitKind::Revert => TransactionKind::Revert,
            CommitKind::GestureAdopt => TransactionKind::GestureAdopt,
            CommitKind::ProgramTransition => TransactionKind::ProgramTransition,
            CommitKind::Root | CommitKind::User => TransactionKind::Action,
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
    /// Raw work of the sealed submission, including undisclosed causes.
    /// Unavailable for ref-only movements and attempts begun before subscription.
    pub work: Option<std::sync::Arc<worth_relational::CommitWork>>,
}

impl TransactionEvent {
    pub(super) fn staged(delta: &RootDelta, validity: &Validity) -> Option<Self> {
        let mut actor = validity.publication.and_then(|(_, actor)| actor);
        let (branch, kind) = match delta.ops().first() {
            Some(RefOp::PublishCommit(record)) => {
                actor = record.meta.account().map(|meta| meta.actor).or(actor);
                (record.branch, record.kind.into())
            }
            Some(RefOp::MoveRef { branch, movement }) => (
                *branch,
                match movement {
                    Move::Undo { .. } => TransactionKind::Undo,
                    Move::Redo { .. } => TransactionKind::Redo,
                    Move::FastForward { .. } => TransactionKind::Merge,
                },
            ),
            _ => (validity.publication?.0, TransactionKind::Action),
        };
        Some(Self {
            branch,
            kind,
            actor,
            commit: None,
            lsn: 0,
            work: None,
        })
    }
}

impl Home {
    pub fn subscribe_transactions(
        &self,
    ) -> Result<worth_signal::DeliveryCursor<TransactionEvent>, crate::Error> {
        let _root = self
            .shared
            .published
            .read()
            .map_err(|_| crate::Error::Poisoned)?;
        self.shared.schema.observe_transaction_work();
        Ok(self.shared.transactions.cursor())
    }
}
