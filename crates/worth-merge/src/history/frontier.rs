//! The commits a walk has yet to read, newest last.

#[cfg(verus_keep_ghost)]
use super::{relation::*, RetainedHistory};
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// One commit to read, and what the walk knows reaches it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    // v2-guard: plain-data
    pub struct FrontierCommit {
        pub generation: u64,
        pub commit: u64,
        /// The target reaches it.
        pub from_target: bool,
        /// The source reaches it.
        pub from_source: bool,
        /// Another common ancestor reaches it.
        pub below_common: bool,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    pub open spec fn older(a: FrontierCommit, b: FrontierCommit) -> bool {
        a.generation < b.generation || (a.generation == b.generation && a.commit < b.commit)
    }

    /// Strictly ascending, so one commit is listed once and the newest is last.
    pub open spec fn in_order(frontier: Seq<FrontierCommit>) -> bool {
        forall|i: int, j: int| #![trigger frontier[i], frontier[j]]
            0 <= i < j < frontier.len() ==> older(frontier[i], frontier[j])
    }

    pub open spec fn exact_generations<H: RetainedHistory>(
        h: &H, frontier: Seq<FrontierCommit>,
    ) -> bool {
        forall|i: int| #![trigger frontier[i]] 0 <= i < frontier.len() ==>
            frontier[i].generation == h.generation(frontier[i].commit)
    }

    /// A mark of the walk.
    pub enum Mark { Target, Source, Below }

    pub open spec fn bears(entry: FrontierCommit, mark: Mark) -> bool {
        match mark {
            Mark::Target => entry.from_target,
            Mark::Source => entry.from_source,
            Mark::Below => entry.below_common,
        }
    }

    pub open spec fn listed(frontier: Seq<FrontierCommit>, commit: u64) -> bool {
        exists|i: int| #![trigger frontier[i]]
            0 <= i < frontier.len() && frontier[i].commit == commit
    }

    pub open spec fn marked(frontier: Seq<FrontierCommit>, commit: u64, mark: Mark) -> bool {
        exists|i: int| #![trigger frontier[i]]
            0 <= i < frontier.len() && frontier[i].commit == commit && bears(frontier[i], mark)
    }

    /// `after` lists what `before` listed and `entry`, with every mark of both.
    pub open spec fn noted(
        before: Seq<FrontierCommit>, entry: FrontierCommit, after: Seq<FrontierCommit>,
    ) -> bool {
        &&& forall|c: u64| #![trigger listed(after, c)]
            listed(after, c) <==> listed(before, c) || c == entry.commit
        &&& forall|c: u64, m: Mark| #![trigger marked(after, c, m)]
            marked(after, c, m) <==> marked(before, c, m) || (c == entry.commit && bears(entry, m))
    }

    /// The commit at `position` gains the marks of `entry`.
    pub proof fn lemma_marks_join(
        before: Seq<FrontierCommit>, entry: FrontierCommit,
        position: int, joined: FrontierCommit, after: Seq<FrontierCommit>,
    )
        requires
            in_order(before),
            0 <= position < before.len(),
            before[position].commit == entry.commit,
            joined.commit == entry.commit,
            joined.generation == before[position].generation,
            joined.from_target == (before[position].from_target || entry.from_target),
            joined.from_source == (before[position].from_source || entry.from_source),
            joined.below_common == (before[position].below_common || entry.below_common),
            after == before.update(position, joined),
        ensures
            in_order(after),
            noted(before, entry, after),
    {
        assert forall|c: u64| #![trigger listed(after, c)]
            listed(after, c) <==> listed(before, c) || c == entry.commit by {
            if listed(after, c) {
                let i = choose|i: int| #![trigger after[i]]
                    0 <= i < after.len() && after[i].commit == c;
                assert(i == position || before[i] == after[i]);
            }
            if listed(before, c) {
                let i = choose|i: int| #![trigger before[i]]
                    0 <= i < before.len() && before[i].commit == c;
                assert(after[i].commit == c);
            }
            if c == entry.commit { assert(after[position].commit == c); }
        }
        assert forall|c: u64, m: Mark| #![trigger marked(after, c, m)]
            marked(after, c, m) <==>
                marked(before, c, m) || (c == entry.commit && bears(entry, m)) by {
            if marked(after, c, m) {
                let i = choose|i: int| #![trigger after[i]]
                    0 <= i < after.len() && after[i].commit == c && bears(after[i], m);
                if i != position { assert(before[i] == after[i]); }
                assert(before[position].commit == entry.commit);
            }
            if marked(before, c, m) {
                let i = choose|i: int| #![trigger before[i]]
                    0 <= i < before.len() && before[i].commit == c && bears(before[i], m);
                assert(after[i].commit == c && bears(after[i], m));
            }
            if c == entry.commit && bears(entry, m) {
                assert(after[position].commit == c && bears(after[position], m));
            }
        }
    }

    /// `entry` enters an ordered frontier at the one position that keeps it so.
    pub proof fn lemma_entry_inserted(
        before: Seq<FrontierCommit>, entry: FrontierCommit, position: int,
        after: Seq<FrontierCommit>,
    )
        requires
            in_order(before),
            0 <= position <= before.len(),
            forall|i: int| #![trigger before[i]] 0 <= i < position ==> older(before[i], entry),
            forall|i: int| #![trigger before[i]]
                position <= i < before.len() ==> older(entry, before[i]),
            after == before.insert(position, entry),
        ensures
            in_order(after),
            noted(before, entry, after),
    {
        assert(after[position] == entry);
        assert forall|i: int, j: int| #![trigger after[i], after[j]]
            0 <= i < j < after.len() implies older(after[i], after[j]) by {
            let was = |k: int| if k < position { k } else { k - 1 };
            if i != position { assert(after[i] == before[was(i)]); }
            if j != position { assert(after[j] == before[was(j)]); }
        }
        assert forall|c: u64| #![trigger listed(after, c)]
            listed(after, c) <==> listed(before, c) || c == entry.commit by {
            if listed(after, c) {
                let i = choose|i: int| #![trigger after[i]]
                    0 <= i < after.len() && after[i].commit == c;
                if i < position { assert(after[i] == before[i]); }
                if i > position { assert(after[i] == before[i - 1]); }
            }
            if listed(before, c) {
                let i = choose|i: int| #![trigger before[i]]
                    0 <= i < before.len() && before[i].commit == c;
                if i < position { assert(after[i] == before[i]); }
                else { assert(after[i + 1] == before[i]); }
            }
        }
        assert forall|c: u64, m: Mark| #![trigger marked(after, c, m)]
            marked(after, c, m) <==>
                marked(before, c, m) || (c == entry.commit && bears(entry, m)) by {
            if marked(after, c, m) {
                let i = choose|i: int| #![trigger after[i]]
                    0 <= i < after.len() && after[i].commit == c && bears(after[i], m);
                if i < position { assert(after[i] == before[i]); }
                if i > position { assert(after[i] == before[i - 1]); }
            }
            if marked(before, c, m) {
                let i = choose|i: int| #![trigger before[i]]
                    0 <= i < before.len() && before[i].commit == c && bears(before[i], m);
                if i < position { assert(after[i] == before[i]); }
                else { assert(after[i + 1] == before[i]); }
            }
        }
    }
}

verus_loop_fn! {
    /// The number of listed commits older than `entry`.
    fn older_than(frontier: &Vec<FrontierCommit>, entry: FrontierCommit) -> (position: usize);
    requires { in_order(frontier@), }
    ensures {
        position <= frontier@.len(),
        forall|i: int| #![trigger frontier@[i]] 0 <= i < position ==> older(frontier@[i], entry),
        forall|i: int| #![trigger frontier@[i]]
            position <= i < frontier@.len() ==> !older(frontier@[i], entry),
    }
    init { let mut position = frontier.len(); }
    while (position > 0 && match frontier.get(position - 1) {
        Some(last) => last.generation > entry.generation
            || (last.generation == entry.generation && last.commit >= entry.commit),
        None => false,
    })
    invariant {
        position <= frontier@.len(),
        forall|i: int| #![trigger frontier@[i]]
            position <= i < frontier@.len() ==> !older(frontier@[i], entry),
    }
    decreases { position }
    step { position -= 1; }
    after {
        verified! {
            if position > 0 {
                assert forall|i: int| #![trigger frontier@[i]] 0 <= i < position implies
                    older(frontier@[i], entry) by {
                    let last = position - 1;
                    assert(older(frontier@[last], entry));
                    if i < last { assert(older(frontier@[i], frontier@[last])); }
                }
            }
        }
        position
    }
}

verus_fn! {
    /// List `entry`, or join its marks to the commit already listed.
    ///
    /// Complexity: O(listed commits), in place.
    pub fn note(frontier: Vec<FrontierCommit>, entry: FrontierCommit)
        -> (after: Vec<FrontierCommit>);
    requires {
        in_order(frontier@),
        forall|i: int| #![trigger frontier@[i]]
            0 <= i < frontier@.len() && frontier@[i].commit == entry.commit ==>
                frontier@[i].generation == entry.generation,
    }
    ensures {
        in_order(after@),
        noted(frontier@, entry, after@),
        forall|i: int| #![trigger after@[i]] 0 <= i < after@.len() ==>
            after@[i].commit == entry.commit && after@[i].generation == entry.generation
            || exists|j: int| #![trigger frontier@[j]] 0 <= j < frontier@.len()
                && frontier@[j].commit == after@[i].commit
                && frontier@[j].generation == after@[i].generation,
    }
    body {
        let position = older_than(&frontier, entry);
        let mut after = frontier;
        let listed_entry = match after.get(position) {
            Some(&listed) if listed.generation == entry.generation && listed.commit == entry.commit => {
                Some(listed)
            }
            Some(_) | None => None,
        };
        if let Some(listed) = listed_entry {
            let joined = FrontierCommit {
                from_target: listed.from_target || entry.from_target,
                from_source: listed.from_source || entry.from_source,
                below_common: listed.below_common || entry.below_common,
                ..listed
            };
            if let Some(slot) = after.get_mut(position) {
                *slot = joined;
            }
            verified! { lemma_marks_join(frontier@, entry, position as int, joined, after@); }
        } else {
            after.insert(position, entry);
            verified! {
                assert forall|i: int| #![trigger frontier@[i]]
                    position <= i < frontier@.len() implies older(entry, frontier@[i]) by {
                    assert(!older(frontier@[i], entry));
                    if i > position { assert(older(frontier@[position as int], frontier@[i])); }
                }
                lemma_entry_inserted(frontier@, entry, position as int, after@);
                assert forall|i: int| #![trigger after@[i]] 0 <= i < after@.len() implies
                    after@[i].commit == entry.commit && after@[i].generation == entry.generation
                    || exists|j: int| #![trigger frontier@[j]] 0 <= j < frontier@.len()
                        && frontier@[j].commit == after@[i].commit
                        && frontier@[j].generation == after@[i].generation by {
                    if i < position { assert(after@[i] == frontier@[i]); }
                    if i > position { assert(after@[i] == frontier@[i - 1]); }
                }
            }
        }
        after
    }
}

verus_loop_fn! {
    /// Whether some listed commit could still be, or lead to, an answer.
    pub fn open(frontier: &Vec<FrontierCommit>) -> (open: bool);
    ensures {
        !open ==> forall|i: int| #![trigger frontier@[i]]
            0 <= i < frontier@.len() ==> frontier@[i].below_common,
        open ==> frontier@.len() > 0,
    }
    init { let mut index = frontier.len(); }
    while (index > 0 && match frontier.get(index - 1) {
        Some(last) => last.below_common,
        None => false,
    })
    invariant {
        index <= frontier@.len(),
        forall|i: int| #![trigger frontier@[i]]
            index <= i < frontier@.len() ==> frontier@[i].below_common,
    }
    decreases { index }
    step { index -= 1; }
    after { index > 0 }
}

/// Size of one traversal frontier entry for caller-owned memory reservations.
pub const FRONTIER_ENTRY_BYTES: usize = std::mem::size_of::<FrontierCommit>();
