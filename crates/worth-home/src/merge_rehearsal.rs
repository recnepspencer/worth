//! The settlement of the last merge worked out in memory, for the next step
//! of the same merge: review, candidate, landing. Each step still plans,
//! settles and judges for itself. A producer is skipped only where every
//! read it made holds in that step's own rows, so nothing decided for one
//! reader ever reaches another.
use std::sync::{Mutex, PoisonError};
use worth_id::CommitId;
use worth_relational::{Reader, Rehearsal, Tx};

#[derive(Default)]
pub(crate) struct RehearsalSlot(Mutex<Option<Rehearsed>>);

struct Rehearsed {
    source: CommitId,
    reader: Option<Reader>,
    rehearsal: Rehearsal,
}

/// Which earlier step may save a merge work.
pub(super) enum Step {
    /// Its cost is seen by one reader, so only that reader's own previews.
    Preview(Option<Reader>),
    /// The trusted writer settles every row, whoever previewed it.
    Landing,
}

impl RehearsalSlot {
    fn slot(&self) -> std::sync::MutexGuard<'_, Option<Rehearsed>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Offers `tx`, just begun to merge `source`, what an earlier step
    /// settled. A settlement whose head has moved is of no use to anyone.
    pub(super) fn offer(&self, tx: &mut Tx, source: CommitId, step: Step) {
        let mut slot = self.slot();
        let Some(kept) = &*slot else { return };
        let head = tx.opening_ref();
        if !kept.rehearsal.stands_on(&head) {
            if kept.rehearsal.branch() == head.id {
                *slot = None;
            }
            return;
        }
        let admitted = match step {
            Step::Preview(reader) => kept.reader == reader,
            Step::Landing => true,
        };
        if admitted && kept.source == source {
            tx.offer(kept.rehearsal.clone());
        }
    }

    /// Keeps what previewing the merge of `source` for `reader` settled.
    pub(super) fn keep(&self, tx: &Tx, source: CommitId, reader: Option<Reader>) {
        if let Some(rehearsal) = tx.rehearsal() {
            *self.slot() = Some(Rehearsed {
                source,
                reader,
                rehearsal: rehearsal.clone(),
            });
        }
    }

    /// Lets go of a merge into `tx`'s head once it has landed.
    pub(super) fn landed(&self, head: &worth_relational::BranchRef) {
        let mut slot = self.slot();
        if (slot.as_ref()).is_some_and(|kept| kept.rehearsal.stands_on(head)) {
            *slot = None;
        }
    }
}
