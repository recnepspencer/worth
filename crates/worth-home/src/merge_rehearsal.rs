//! The settlement of the last merge each principal worked out in memory, for
//! the next step of the same merge: review, candidate, landing. Every step
//! still plans, settles and judges for itself, and the draft refuses a
//! settlement of another merge or another reader. How much work was saved
//! shows in what a step costs and in its receipt, so nobody is served what
//! another previewed, nor the same principal what it saw for another purpose.
//!
//! Keeping one is a convenience, so what is kept is bounded by who asks, not
//! by what they ask: one each, and few in all.
use std::sync::{Mutex, MutexGuard, PoisonError};
use worth_id::EntityId;
use worth_relational::{BranchRef, DbRoot, Reader, Rehearsal, Tx};

/// The most settlements one home keeps. Past it the one kept longest goes,
/// and its principal's next step settles afresh.
const KEPT: usize = 16;

/// One settlement a principal, the one kept longest first. The trusted
/// system, which is no principal, is `None`.
type Kept = Vec<(Option<EntityId>, Rehearsal)>;

#[derive(Default)]
pub(crate) struct RehearsalSlot(Mutex<Kept>);

impl RehearsalSlot {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Settles `tx`, just begun, for `reader`, and offers it what the same
    /// reader last previewed.
    pub(super) fn offer(&self, tx: &mut Tx, reader: Option<Reader>) -> Result<(), crate::Error> {
        tx.settle_for(reader)?;
        let mut kept = self.kept();
        kept.retain(|(_, rehearsal)| !superseded(rehearsal.reference(), tx.opening_root()));
        let principal = reader.map(Reader::principal);
        if let Some((_, rehearsal)) = kept.iter().find(|(whose, _)| *whose == principal) {
            tx.offer(rehearsal.clone());
        }
        Ok(())
    }

    /// Keeps what previewing a merge settled, in place of the last one its
    /// principal previewed.
    pub(super) fn keep(&self, tx: &Tx) {
        let Some(rehearsal) = tx.rehearsal() else {
            return;
        };
        let principal = rehearsal.reader().map(Reader::principal);
        let mut kept = self.kept();
        kept.retain(|(whose, _)| *whose != principal);
        if kept.len() >= KEPT {
            kept.remove(0);
        }
        kept.push((principal, rehearsal.clone()));
    }

    /// Lets go of every merge into `head` once one of them has landed.
    pub(super) fn landed(&self, head: &BranchRef) {
        self.kept()
            .retain(|(_, rehearsal)| rehearsal.reference() != head);
    }
}

/// Whether `root` has already moved past `settled`. A root older than the
/// settlement says nothing about it.
fn superseded(settled: &BranchRef, root: &DbRoot) -> bool {
    root.reference(settled.id)
        .is_ok_and(|now| now.movement_generation > settled.movement_generation)
}
