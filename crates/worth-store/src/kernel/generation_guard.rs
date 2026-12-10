//! The page-slot generation fence.
//!
//! A slot is admitted for reuse only after a completed retirement barrier,
//! with no overlapping in-flight writeback, at a generation strictly above
//! every overlapping generation already seen; a frame serves a request only
//! at the exact identity it was filled under. Together they refuse the ABA
//! read of a reused slot through a stale reference.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// One arena range `[offset, offset + length)`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) struct GuardRange {
        pub(crate) arena: u64,
        pub(crate) offset: u64,
        pub(crate) length: u64,
    }

    /// A range and the generation it was allocated under.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) struct GuardIdentity {
        pub(crate) range: GuardRange,
        pub(crate) generation: u64,
    }

    /// The durable barrier that last moved a range toward reuse.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum ReuseBarrier {
        /// Freed in memory; the checkpoint that forgets it is not durable yet.
        /// The store retires slots in memory only after that checkpoint is
        /// published, so it never presents this barrier; the proof (and the
        /// mutant that admits it) keep it as the case reuse must refuse.
        #[allow(dead_code)]
        RetirementIncomplete,
        /// A durable checkpoint no longer references the range.
        CompletedRetirement,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    pub(crate) open spec fn spec_before_end(x: u64, start: u64, length: u64) -> bool {
        (x as int) < (start as int) + (length as int)
    }

    pub(crate) open spec fn spec_overlaps(a: GuardRange, b: GuardRange) -> bool {
        a.arena == b.arena
            && spec_before_end(a.offset, b.offset, b.length)
            && spec_before_end(b.offset, a.offset, a.length)
    }

    pub(crate) open spec fn spec_drained(range: GuardRange, writes: Seq<GuardRange>) -> bool {
        forall|i: int| #![auto] 0 <= i < writes.len() ==> !spec_overlaps(range, writes[i])
    }

    pub(crate) open spec fn spec_exceeds_seen(range: GuardRange, seen: Seq<GuardIdentity>, next: u64) -> bool {
        forall|i: int| #![auto] 0 <= i < seen.len() && spec_overlaps(range, seen[i].range)
            ==> seen[i].generation < next
    }
}

verus_fn! {
    /// `x < start + length` evaluated without overflow.
    fn before_end(x: u64, start: u64, length: u64) -> (result: bool);
    ensures { result == spec_before_end(x, start, length), }
    body {
        x < start || x - start < length
    }
}

verus_fn! {
    /// Exact, split and coalesced sub/super-range overlap in one arena.
    pub(crate) fn ranges_overlap(a: GuardRange, b: GuardRange) -> (result: bool);
    ensures { result == spec_overlaps(a, b), }
    body {
        a.arena == b.arena
            && before_end(a.offset, b.offset, b.length)
            && before_end(b.offset, a.offset, a.length)
    }
}

verus_loop_fn! {
    /// No in-flight writeback overlaps `range`.
    fn writebacks_drained(range: GuardRange, writes: &[GuardRange]) -> (result: bool);
    ensures { result == spec_drained(range, writes@), }
    init {
        let mut i: usize = 0;
    }
    while (i < writes.len())
    invariant {
        0 <= i <= writes@.len(),
        forall|k: int| #![auto] 0 <= k < i ==> !spec_overlaps(range, writes@[k]),
    }
    decreases { writes@.len() - i, }
    step {
        // `i < len`; a missing writeback reads as overlapping.
        let overlaps = match writes.get(i) {
            Some(write) => ranges_overlap(range, *write),
            None => true,
        };
        if overlaps {
            return false;
        }
        i += 1;
    }
    after {
        true
    }
}

verus_loop_fn! {
    /// `next` is strictly above every generation seen on an overlapping range.
    fn exceeds_seen_generations(
        range: GuardRange,
        seen: &[GuardIdentity],
        next: u64,
    ) -> (result: bool);
    ensures { result == spec_exceeds_seen(range, seen@, next), }
    init {
        let mut i: usize = 0;
    }
    while (i < seen.len())
    invariant {
        0 <= i <= seen@.len(),
        forall|k: int| #![auto] 0 <= k < i && spec_overlaps(range, seen@[k].range)
            ==> seen@[k].generation < next,
    }
    decreases { seen@.len() - i, }
    step {
        // `i < len`; a missing identity refuses reuse.
        let entry = match seen.get(i) {
            Some(entry) => *entry,
            None => return false,
        };
        if ranges_overlap(range, entry.range) && entry.generation >= next {
            return false;
        }
        i += 1;
    }
    after {
        true
    }
}

verus_fn! {
    /// Whether `range` may be handed to the allocator at generation `next`.
    pub(crate) fn can_admit_for_reuse(
        range: GuardRange,
        writes: &[GuardRange],
        barrier: ReuseBarrier,
        seen: &[GuardIdentity],
        next: u64,
    ) -> (result: bool);
    ensures {
        result == (barrier == ReuseBarrier::CompletedRetirement
            && spec_drained(range, writes@)
            && spec_exceeds_seen(range, seen@, next)),
    }
    body {
        let admits = matches!(barrier, ReuseBarrier::CompletedRetirement);
        admits && writebacks_drained(range, writes) && exceeds_seen_generations(range, seen, next)
    }
}

verus_fn! {
    /// A frame serves a request only at the exact identity it was filled under.
    pub(crate) fn frame_lookup_matches(frame: GuardIdentity, request: GuardIdentity) -> (result: bool);
    ensures { result == (frame == request), }
    body {
        frame.range.arena == request.range.arena
            && frame.range.offset == request.range.offset
            && frame.range.length == request.range.length
            && frame.generation == request.generation
    }
}
