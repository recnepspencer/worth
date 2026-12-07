use std::collections::BTreeMap;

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
}

/// A two-tier CLOCK of evictable frames. First-touch frames enter probation.
/// Referenced frames move onto the protected clock when the hand visits them.
/// One-touch scans keep replacing probationary frames while probation has victims.
#[derive(Default)]
pub(super) struct EvictionClock {
    next: u64,
    probation: BTreeMap<u64, FrameId>,
    protected: BTreeMap<u64, FrameId>,
}

impl EvictionClock {
    pub(super) fn push(&mut self, id: FrameId, tier: ClockTier) -> ClockPosition {
        let order = self.next;
        self.next = order
            .checked_add(1)
            .expect("cache clock sequence exhausted");
        self.tier(tier).insert(order, id);
        ClockPosition { tier, order }
    }

    pub(super) fn remove(&mut self, position: ClockPosition) {
        self.tier(position.tier).remove(&position.order);
    }

    pub(super) fn next_candidate(&mut self) -> Option<FrameId> {
        self.probation
            .pop_first()
            .or_else(|| self.protected.pop_first())
            .map(|(_, id)| id)
    }

    fn tier(&mut self, tier: ClockTier) -> &mut BTreeMap<u64, FrameId> {
        match tier {
            ClockTier::Probation => &mut self.probation,
            ClockTier::Protected => &mut self.protected,
        }
    }
}
