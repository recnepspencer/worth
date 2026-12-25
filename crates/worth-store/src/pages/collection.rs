//! Reachability collection of pages at a checkpoint using a compact 1-bit-per-slot
//! bitset and streaming live-slot retirement through the verified validator.

use std::collections::BTreeMap;

use worth_id::usize_to_u64;

use crate::kernel::{plan_reclaim_intent, ReachSpan, ReclaimCoverage, ReclaimVerdict};
use crate::pages::checkpoint_view::{CheckpointSnapshot, LiveLookup};
use crate::pages::table::Slot;
use crate::{Error, PageRef};

/// The reach space page slots are projected into.
const PAGE_SPACE: u64 = 1;

/// Compact dense bitset over `0..slot_count` (1 bit per slot).
pub(super) struct SlotBits {
    words: Vec<u64>,
}

impl SlotBits {
    fn new(slot_count: u64) -> Result<Self, Error> {
        let word_count = usize::try_from(slot_count.div_ceil(64)).map_err(|_| Error::Exhausted)?;
        Ok(Self {
            words: vec![0; word_count],
        })
    }

    pub(super) fn contains(&self, slot: u64) -> bool {
        let Ok(word_idx) = usize::try_from(slot / 64) else {
            return false;
        };
        let bit = 1u64 << (slot % 64);
        self.words
            .get(word_idx)
            .is_some_and(|word| (*word & bit) != 0)
    }

    fn insert(&mut self, slot: u64) -> bool {
        let Ok(word_idx) = usize::try_from(slot / 64) else {
            return false;
        };
        let bit = 1u64 << (slot % 64);
        let Some(word) = self.words.get_mut(word_idx) else {
            return false;
        };
        if (*word & bit) != 0 {
            return false;
        }
        *word |= bit;
        true
    }

    /// Every set slot as maximal runs of consecutive slots, ascending.
    fn coalesce(&self) -> Vec<ReachSpan> {
        let mut spans: Vec<ReachSpan> = Vec::new();
        for (word_idx, &word_val) in self.words.iter().enumerate() {
            let mut bits = word_val;
            let base = usize_to_u64(word_idx) * 64;
            while bits != 0 {
                let tz = u64::from(bits.trailing_zeros());
                let slot = base + tz;
                match spans.last_mut() {
                    Some(span) if span.last.checked_add(1) == Some(slot) => span.last = slot,
                    _ => spans.push(ReachSpan {
                        space: PAGE_SPACE,
                        key: 0,
                        first: slot,
                        last: slot,
                    }),
                }
                bits &= bits - 1;
            }
        }
        spans
    }
}

/// Every slot reachable from `roots` through child links, resolved purely in
/// memory against the single-pass `CheckpointSnapshot` and overlay.
pub(super) fn reachable(
    snap: &CheckpointSnapshot,
    overlay: &BTreeMap<u64, (u64, Slot)>,
    slot_count: u64,
    roots: &[PageRef],
) -> Result<SlotBits, Error> {
    let mut reach = SlotBits::new(slot_count)?;
    let mut stack: Vec<PageRef> = roots.to_vec();
    while let Some(page) = stack.pop() {
        let live = snap.verify_live(overlay, page)?;
        if reach.insert(page.slot()) {
            match live {
                LiveLookup::Overlay(children) => stack.extend(children.iter().copied()),
                LiveLookup::Disk(entry) if entry.child_count > 0 => {
                    let body = snap.children_body_checked(page.slot(), entry)?;
                    for &raw in body.as_chunks::<16>().0 {
                        stack.push(PageRef::from_bytes(raw));
                    }
                }
                LiveLookup::Disk(_) => {}
            }
        }
    }
    Ok(reach)
}

/// The protected spans that could meet `slot`: the run at or before it.
fn neighbourhood(spans: &[ReachSpan], slot: u64) -> &[ReachSpan] {
    let at = spans.partition_point(|span| span.first <= slot);
    spans.get(at.saturating_sub(1)..at).unwrap_or_default()
}

/// The live slots outside `reach` the validator admits for retirement.
pub(super) fn retirement_plan(
    snap: &CheckpointSnapshot,
    overlay: &BTreeMap<u64, (u64, Slot)>,
    reach: &SlotBits,
) -> Vec<u64> {
    let spans = reach.coalesce();
    let mut retire = Vec::new();
    let mut visit = |slot: u64| {
        let candidate = [ReachSpan {
            space: PAGE_SPACE,
            key: 0,
            first: slot,
            last: slot,
        }];
        let verdict = plan_reclaim_intent(
            &candidate,
            neighbourhood(&spans, slot),
            &[],
            ReclaimCoverage::CanonicalSuccessor,
        );
        if verdict == ReclaimVerdict::Admit {
            retire.push(slot);
        }
    };
    for (idx, &entry) in snap.disk_slots().iter().enumerate() {
        let slot = usize_to_u64(idx);
        let is_live = match overlay.get(&slot) {
            Some((_, Slot::Live(_))) => true,
            Some((_, Slot::Free { .. } | Slot::Retired { .. })) => false,
            None => entry.live,
        };
        if is_live {
            visit(slot);
        }
    }
    for (&slot, (_, state)) in overlay.range(snap.disk_slot_count()..) {
        if matches!(state, Slot::Live(_)) {
            visit(slot);
        }
    }
    retire
}
