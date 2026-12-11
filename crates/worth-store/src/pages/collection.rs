//! Reachability collection of pages at a checkpoint.
//!
//! The live pages are exactly those reachable through child links from the
//! checkpoint's roots and from every root a live [`crate::RootPin`]
//! protects. Every other live page is retired, but only after the verified
//! reclamation plan validator admits it against the protected reach.

use std::collections::BTreeSet;

use crate::kernel::{plan_reclaim_intent, ReachSpan, ReclaimCoverage, ReclaimVerdict};
use crate::pages::table::PageTable;
use crate::{Error, PageRef};

/// The reach space page slots are projected into.
const PAGE_SPACE: u64 = 1;

/// Every slot reachable from `roots` through child links.
pub(super) fn reachable(table: &PageTable, roots: &[PageRef]) -> Result<BTreeSet<u64>, Error> {
    let mut reach = BTreeSet::new();
    let mut stack: Vec<PageRef> = roots.to_vec();
    while let Some(page) = stack.pop() {
        let live = table.live(page)?;
        if reach.insert(page.slot()) {
            stack.extend(live.children.iter().copied());
        }
    }
    Ok(reach)
}

/// `reach` as maximal runs of consecutive slots, ascending.
fn coalesce(reach: &BTreeSet<u64>) -> Vec<ReachSpan> {
    let mut spans: Vec<ReachSpan> = Vec::new();
    for &slot in reach {
        match spans.last_mut() {
            Some(span) if span.last.checked_add(1) == Some(slot) => span.last = slot,
            _ => spans.push(ReachSpan {
                space: PAGE_SPACE,
                key: 0,
                first: slot,
                last: slot,
            }),
        }
    }
    spans
}

/// The protected spans that could meet `slot`: the run at or before it.
fn neighbourhood(spans: &[ReachSpan], slot: u64) -> &[ReachSpan] {
    let at = spans.partition_point(|span| span.first <= slot);
    // `partition_point` never passes the end, so the range always exists.
    spans.get(at.saturating_sub(1)..at).unwrap_or_default()
}

/// The live slots outside `reach` the validator admits for retirement.
pub(super) fn retirement_plan(table: &PageTable, reach: &BTreeSet<u64>) -> Vec<u64> {
    let spans = coalesce(reach);
    let mut retire = Vec::new();
    for (slot, _) in table.live_slots() {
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
    }
    retire
}
