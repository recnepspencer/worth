use std::collections::BTreeMap;

use super::slab::PAGE_BYTES;

pub(super) type FrameId = u64;

#[derive(Clone, Copy, Default)]
pub(super) enum ClockTier {
    #[default]
    Probation,
    Protected,
}

#[derive(Clone, Copy)]
pub(super) struct ClockPosition {
    tier: ClockTier,
    order: u64,
    bytes: usize,
}

/// A two-tier CLOCK of evictable frames with a bounded protected tier.
/// First-touch frames enter probation. Referenced frames move onto the
/// protected clock when the hand visits them; once `protected_bytes` exceeds
/// `protected_limit`, victims are drawn from the protected clock so working-set
/// shifts cannot be locked out by cold protected pages.
pub(super) struct EvictionClock {
    next: u64,
    protected_limit: usize,
    protected_bytes: usize,
    probation: BTreeMap<u64, (FrameId, usize)>,
    protected: BTreeMap<u64, (FrameId, usize)>,
}

impl EvictionClock {
    pub(super) fn new(capacity_bytes: usize) -> Self {
        let three_quarters = (capacity_bytes / 4) * 3;
        let two_page_probation = capacity_bytes.saturating_sub(2 * PAGE_BYTES);
        Self {
            next: 0,
            protected_limit: three_quarters.min(two_page_probation),
            protected_bytes: 0,
            probation: BTreeMap::new(),
            protected: BTreeMap::new(),
        }
    }

    pub(super) const fn promotion_tier(&self) -> ClockTier {
        if self.protected_limit == 0 {
            ClockTier::Probation
        } else {
            ClockTier::Protected
        }
    }

    pub(super) fn push(&mut self, id: FrameId, tier: ClockTier, bytes: usize) -> ClockPosition {
        let order = self.next;
        self.next = order
            .checked_add(1)
            .expect("cache clock sequence exhausted");
        if matches!(tier, ClockTier::Protected) {
            self.protected_bytes += bytes;
        }
        self.tier(tier).insert(order, (id, bytes));
        ClockPosition { tier, order, bytes }
    }

    pub(super) fn remove(&mut self, position: ClockPosition) {
        if self.tier(position.tier).remove(&position.order).is_some()
            && matches!(position.tier, ClockTier::Protected)
        {
            self.protected_bytes -= position.bytes;
        }
    }

    pub(super) fn next_candidate(&mut self) -> Option<FrameId> {
        if self.protected_bytes > self.protected_limit
            && let Some((_, (id, bytes))) = self.protected.pop_first()
        {
            self.protected_bytes -= bytes;
            return Some(id);
        }
        if let Some((_, (id, _))) = self.probation.pop_first() {
            return Some(id);
        }
        self.protected.pop_first().map(|(_, (id, bytes))| {
            self.protected_bytes -= bytes;
            id
        })
    }

    fn tier(&mut self, tier: ClockTier) -> &mut BTreeMap<u64, (FrameId, usize)> {
        match tier {
            ClockTier::Probation => &mut self.probation,
            ClockTier::Protected => &mut self.protected,
        }
    }
}
