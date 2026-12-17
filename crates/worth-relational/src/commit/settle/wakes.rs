//! How often settled names may wake their readers again. A pass whose
//! wakes reach a producer never woken before in this settlement is forward
//! progress, and costs nothing: a finite chain of names, each settling the
//! next producer's input, wakes a new producer every pass and settles
//! however long it is. A pass that wakes only producers already woken
//! spends one of a fixed budget, which is enough for references swept and
//! names settled to wake every level again, so feedback between the same
//! producers refuses within a few passes, never after thousands.

use std::collections::BTreeSet;

use crate::derived::{DerivedState, Target};
use crate::Error;

pub(super) struct Wakes {
    woken: BTreeSet<Target>,
    remaining: usize,
}

impl Wakes {
    /// The budget of a schema with `levels` keyed producers.
    pub(super) fn new(levels: usize) -> Self {
        Self {
            woken: BTreeSet::new(),
            remaining: levels.saturating_mul(levels.saturating_add(2)),
        }
    }

    /// Counts the pass that woke what `state` now leaves unsettled.
    pub(super) fn pass(&mut self, state: &DerivedState) -> Result<(), Error> {
        let mut progressed = false;
        for node in state.unsettled() {
            if let Some(target) = state.target_of(node) {
                progressed |= self.woken.insert(target);
            }
        }
        if progressed {
            return Ok(());
        }
        self.remaining = (self.remaining.checked_sub(1))
            .ok_or(Error::Schema("cyclic emitted subject dependency"))?;
        Ok(())
    }
}
