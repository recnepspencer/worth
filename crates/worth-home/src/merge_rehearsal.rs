//! The settlement of the last merge each reader worked out in memory, for
//! that reader's next step of the same merge: review, candidate, landing.
//! Every step still plans, settles and judges for itself, and the draft
//! refuses a settlement of another merge. How much work was saved shows in
//! what a step costs and in its receipt, so a reader is served only what
//! that same reader previewed, and never loses it to another's preview.
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use worth_relational::{BranchRef, DbRoot, Reader, Rehearsal, Tx};

/// By reader. The trusted system, which is nobody's reader, is `None` and
/// is likewise served only its own.
type Kept = BTreeMap<Option<Reader>, Rehearsal>;

#[derive(Default)]
pub(crate) struct RehearsalSlot(Mutex<Kept>);

impl RehearsalSlot {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Offers `tx`, just begun for `reader`, what `reader` last previewed.
    pub(super) fn offer(&self, tx: &mut Tx, reader: Option<Reader>) {
        let mut kept = self.kept();
        kept.retain(|_, rehearsal| !superseded(rehearsal.reference(), tx.opening_root()));
        if let Some(rehearsal) = kept.get(&reader) {
            tx.offer(rehearsal.clone());
        }
    }

    /// Keeps what previewing a merge for `reader` settled.
    pub(super) fn keep(&self, tx: &Tx, reader: Option<Reader>) {
        if let Some(rehearsal) = tx.rehearsal() {
            self.kept().insert(reader, rehearsal.clone());
        }
    }

    /// Lets go of every merge into `head` once one of them has landed.
    pub(super) fn landed(&self, head: &BranchRef) {
        self.kept()
            .retain(|_, rehearsal| rehearsal.reference() != head);
    }
}

/// Whether `root` has already moved past `settled`. A root older than the
/// settlement says nothing about it.
fn superseded(settled: &BranchRef, root: &DbRoot) -> bool {
    root.reference(settled.id)
        .is_ok_and(|now| now.movement_generation > settled.movement_generation)
}
