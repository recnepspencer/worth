//! Reachability collection of pages at a checkpoint using a compact 1-bit-per-slot
//! bitset and streaming live-slot retirement through the verified validator.

use worth_id::usize_to_u64;

use crate::kernel::{plan_reclaim_intent, ReachSpan, ReclaimCoverage, ReclaimVerdict};
use crate::pages::disk_index::ChildrenBuf;
use crate::pages::table::PageTable;
use crate::{Error, Media, PageRef};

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

/// Every slot reachable from `roots` through child links.
pub(super) fn reachable(
    table: &mut PageTable,
    media: &dyn Media,
    children_buf: &ChildrenBuf,
    roots: &[PageRef],
) -> Result<SlotBits, Error> {
    let mut reach = SlotBits::new(table.slot_count())?;
    let mut stack: Vec<PageRef> = roots.to_vec();
    while let Some(page) = stack.pop() {
        table.live(media, page)?;
        if reach.insert(page.slot()) {
            let children = table.children_with_buf(media, children_buf, page)?;
            stack.extend(children);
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
    table: &PageTable,
    media: &dyn Media,
    reach: &SlotBits,
) -> Result<Vec<u64>, Error> {
    let spans = reach.coalesce();
    let mut retire = Vec::new();
    table.for_each_live_slot(media, |slot, _| {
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
        Ok(())
    })?;
    Ok(retire)
}
