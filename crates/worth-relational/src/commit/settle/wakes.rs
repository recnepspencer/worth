//! How often settled names may wake their readers again. A pass whose
//! wakes reach a producer never woken before in this settlement is forward
//! progress, and costs nothing: a finite chain of names, each settling the
//! next producer's input, wakes a new producer every pass and settles
//! however long it is. A pass that wakes only producers already woken
//! spends one of a fixed budget, which is enough for references swept and
//! names settled to wake every level again, so feedback between the same
//! producers refuses within a few passes, never after thousands. A pass
//! wakes only what it left unsettled that was not already: a reader marked
//! before the names settled, held behind an earlier stage, waits for that
//! stage, not for the names, and is not woken by them. Names that settle
//! and wake no reader at all are progress too, and free: settling empties
//! the names pending, which only a producer emitting again refills. A pass
//! with no names pending that wakes nothing still costs one, so a boundary
//! with nothing to settle cannot repeat without end.

use std::collections::BTreeSet;

use super::Stages;
use crate::derived::Target;
use crate::Error;

pub(super) struct Wakes {
    pub(super) visits: u64,
    woken: BTreeSet<Target>,
    remaining: usize,
    woke: bool,
    progressed: bool,
    /// Whether the pass found names pending to settle.
    pending: bool,
}

impl Wakes {
    /// The budget of a schema with `levels` keyed producers.
    pub(super) fn new(levels: usize) -> Self {
        Self {
            visits: 0,
            woken: BTreeSet::new(),
            remaining: levels.saturating_mul(levels.saturating_add(2)),
            woke: false,
            progressed: false,
            pending: false,
        }
    }

    /// commit_phase reports the newly marked nodes. Already queued readers
    /// do not count as wakes and need no snapshot of all remaining marks.
    pub(super) fn observe(&mut self, stages: &Stages<'_>) {
        for &node in &stages.ready_entered {
            self.visits += 1;
            if let Some(target) = stages.state.target_of(node) {
                self.woke = true;
                self.progressed |= self.woken.insert(target);
            }
        }
    }

    pub(super) fn before(&mut self, pending: bool) {
        self.pending = pending;
        self.woke = false;
        self.progressed = false;
    }

    pub(super) fn pass(&mut self, published: bool) -> Result<(), Error> {
        if self.progressed || ((self.pending || published) && !self.woke) {
            return Ok(());
        }
        self.remaining = (self.remaining.checked_sub(1))
            .ok_or(Error::Schema("cyclic emitted subject dependency"))?;
        Ok(())
    }
}
