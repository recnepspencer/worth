//! Which root generations a durable pin still holds.
//!
//! Liveness is a counted index of held generations, not a walk over the
//! roots between two generations or over every pin: a generation is live
//! exactly while its hold count is nonzero, answered in O(1), and a range
//! query visits only the live generations inside it. The instant the last
//! hold on a generation is released, that generation is no longer live, so
//! retirement need not wait for any later pass to rediscover it.

use std::collections::{BTreeSet, HashMap};
use std::ops::RangeBounds;

#[derive(Debug, Default)]
pub(in crate::physical_runtime) struct DurableLineageLiveness {
    holds: HashMap<u64, u32>,
    live: BTreeSet<u64>,
}

impl DurableLineageLiveness {
    /// Adds one hold on `generation`.
    pub(in crate::physical_runtime) fn hold(&mut self, generation: u64) {
        let count = self.holds.entry(generation).or_insert(0);
        *count = count
            .checked_add(1)
            .expect("durable lineage hold count exhausted");
        self.live.insert(generation);
    }

    /// Releases one hold on `generation`; returns whether that was its last.
    /// Releasing a generation that holds nothing is a no-op.
    pub(in crate::physical_runtime) fn release(&mut self, generation: u64) -> bool {
        let Some(count) = self.holds.get_mut(&generation) else {
            return false;
        };
        *count -= 1;
        if *count != 0 {
            return false;
        }
        self.holds.remove(&generation);
        self.live.remove(&generation);
        true
    }

    /// Whether any hold names exactly `generation`.
    #[cfg(test)]
    pub(in crate::physical_runtime) fn is_live(&self, generation: u64) -> bool {
        self.holds.contains_key(&generation)
    }

    /// The oldest live generation inside `range`.
    pub(in crate::physical_runtime) fn first_live_in(
        &self,
        range: impl RangeBounds<u64>,
    ) -> Option<u64> {
        self.live.range(range).next().copied()
    }

    /// Every live generation inside `range`, oldest first.
    pub(in crate::physical_runtime) fn live_in(
        &self,
        range: impl RangeBounds<u64>,
    ) -> BTreeSet<u64> {
        self.live.range(range).copied().collect()
    }

    /// Number of distinct live generations.
    #[cfg(test)]
    pub(in crate::physical_runtime) fn live_generations(&self) -> usize {
        self.live.len()
    }
}

#[cfg(test)]
#[path = "tests/lineage_liveness.rs"]
mod tests;
