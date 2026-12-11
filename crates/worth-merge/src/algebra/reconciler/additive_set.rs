//! An add-wins observed-remove set: every add carries its own tag, so a
//! remove consumes only the adds it saw.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// One add of a set member: the member's key and the add's unique tag.
    /// A set lists its adds strictly ascending by `(member, tag)`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    // v2-guard: plain-data
    pub struct SetEntry {
        pub member: u64,
        pub tag: u64,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    pub open spec fn entry_lt(left: SetEntry, right: SetEntry) -> bool {
        left.member < right.member || (left.member == right.member && left.tag < right.tag)
    }

    /// Strictly ascending, so each add is listed once.
    pub open spec fn ascending(entries: Seq<SetEntry>) -> bool {
        forall|i: int, j: int| #![trigger entries[i], entries[j]]
            0 <= i < j < entries.len() ==> entry_lt(entries[i], entries[j])
    }

    /// `(T ∩ S) ∪ (T \ B) ∪ (S \ B)`: an add both sides kept, or one side
    /// made since the base.
    pub open spec fn kept(base: bool, target: bool, source: bool) -> bool {
        (target && source) || (target && !base) || (source && !base)
    }

    pub open spec fn merged_has(
        base: Seq<SetEntry>, target: Seq<SetEntry>, source: Seq<SetEntry>, entry: SetEntry,
    ) -> bool {
        kept(base.contains(entry), target.contains(entry), source.contains(entry))
    }

    /// `merged` is the canonical listing of the merge of `target` and
    /// `source` over `base`.
    pub open spec fn is_merge(
        base: Seq<SetEntry>, target: Seq<SetEntry>, source: Seq<SetEntry>, merged: Seq<SetEntry>,
    ) -> bool {
        ascending(merged)
            && forall|e: SetEntry| #[trigger] merged.contains(e)
                == merged_has(base, target, source, e)
    }

    /// `entry` sorts before the unread rest of `entries` from `at`.
    pub open spec fn before_rest(entry: SetEntry, entries: Seq<SetEntry>, at: int) -> bool {
        at >= entries.len() || entry_lt(entry, entries[at])
    }

    /// `entry` sorts before both unread fronts.
    pub open spec fn read_past(
        entry: SetEntry, target: Seq<SetEntry>, t: int, source: Seq<SetEntry>, s: int,
    ) -> bool {
        before_rest(entry, target, t) && before_rest(entry, source, s)
    }
}

verus_fn! {
    fn entry_before(left: SetEntry, right: SetEntry) -> (before: bool);
    ensures { before == entry_lt(left, right), }
    body {
        left.member < right.member || (left.member == right.member && left.tag < right.tag)
    }
}

verus_loop_fn! {
    /// Whether `entries` is strictly ascending.
    fn is_ascending(entries: &Vec<SetEntry>) -> (canonical: bool);
    ensures { canonical == ascending(entries@), }
    init {
        let mut index: usize = 1;
    }
    while (index < entries.len())
    invariant {
        1 <= index,
        entries@.len() == 0 || index <= entries@.len(),
        forall|i: int, j: int| #![trigger entries@[i], entries@[j]]
            0 <= i < j < index && j < entries@.len() ==> entry_lt(entries@[i], entries@[j]),
    }
    decreases { entries.len() - index }
    step {
        let ordered = match (entries.get(index - 1), entries.get(index)) {
            (Some(&previous), Some(&next)) => entry_before(previous, next),
            (None, _) | (_, None) => true,
        };
        if !ordered {
            verified! { assert(!entry_lt(entries@[index - 1], entries@[index as int])); }
            return false;
        }
        verified! {
            assert forall|i: int| #![trigger entries@[i]] 0 <= i < index
                implies entry_lt(entries@[i], entries@[index as int]) by {
                if i < index - 1 { assert(entry_lt(entries@[i], entries@[index - 1])); }
            }
        }
        index += 1;
    }
    after {
        true
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    /// Where an ascending listing would hold `entry`, given everything before
    /// `at` sorts below it and `entries[at]` does not.
    proof fn lemma_front_decides(entries: Seq<SetEntry>, at: int, entry: SetEntry)
        requires
            ascending(entries),
            0 <= at <= entries.len(),
            forall|i: int| #![trigger entries[i]] 0 <= i < at ==> entry_lt(entries[i], entry),
            at < entries.len() ==> entries[at] == entry || entry_lt(entry, entries[at]),
        ensures entries.contains(entry) == (at < entries.len() && entries[at] == entry),
    {
        if entries.contains(entry) {
            let i = choose|i: int| 0 <= i < entries.len() && entries[i] == entry;
            if i > at { assert(entry_lt(entries[at], entries[i])); }
        }
        if at < entries.len() && entries[at] == entry { assert(entries.contains(entry)); }
    }

    /// Advancing the fronts past `entry` keeps everything read so far read.
    proof fn lemma_fronts_advance(
        target: Seq<SetEntry>, t: int, nt: int, source: Seq<SetEntry>, s: int, ns: int,
        entry: SetEntry, e: SetEntry,
    )
        requires
            ascending(target), ascending(source),
            0 <= t <= nt <= target.len(), 0 <= s <= ns <= source.len(),
            nt == t || (nt == t + 1 && target[t] == entry),
            ns == s || (ns == s + 1 && source[s] == entry),
            nt == t ==> before_rest(entry, target, t),
            ns == s ==> before_rest(entry, source, s),
            read_past(e, target, t, source, s) || e == entry,
        ensures read_past(e, target, nt, source, ns),
    {
        if nt == t + 1 && nt < target.len() { assert(entry_lt(target[t], target[nt])); }
        if ns == s + 1 && ns < source.len() { assert(entry_lt(source[s], source[ns])); }
    }

    /// An entry of either side read past the advanced fronts was read
    /// before, or is the entry just taken.
    proof fn lemma_fronts_exact(
        target: Seq<SetEntry>, t: int, nt: int, source: Seq<SetEntry>, s: int, ns: int,
        entry: SetEntry, e: SetEntry,
    )
        requires
            ascending(target), ascending(source),
            0 <= t <= nt <= target.len(), 0 <= s <= ns <= source.len(),
            nt == t || (nt == t + 1 && target[t] == entry),
            ns == s || (ns == s + 1 && source[s] == entry),
            nt == t ==> before_rest(entry, target, t),
            ns == s ==> before_rest(entry, source, s),
            forall|i: int| #![trigger target[i]] 0 <= i < t ==> read_past(target[i], target, t, source, s),
            forall|j: int| #![trigger source[j]] 0 <= j < s ==> read_past(source[j], target, t, source, s),
            target.contains(e) || source.contains(e),
            read_past(e, target, nt, source, ns),
        ensures read_past(e, target, t, source, s) || e == entry,
    {
        if e != entry && !read_past(e, target, t, source, s) {
            // `e` sorts at or past an old front, so it sorts above `entry`.
            assert(entry_lt(entry, e));
            if target.contains(e) {
                let i = choose|i: int| 0 <= i < target.len() && target[i] == e;
                if i >= t && t < target.len() && i != t { assert(entry_lt(target[t], target[i])); }
                if nt < target.len() && i >= nt { assert(entry_lt(target[nt], target[i]) || i == nt); }
            } else {
                let j = choose|j: int| 0 <= j < source.len() && source[j] == e;
                if j >= s && s < source.len() && j != s { assert(entry_lt(source[s], source[j])); }
                if ns < source.len() && j >= ns { assert(entry_lt(source[ns], source[j]) || j == ns); }
            }
        }
    }

    proof fn lemma_push_contains(entries: Seq<SetEntry>, pushed: SetEntry, e: SetEntry)
        ensures entries.push(pushed).contains(e) == (entries.contains(e) || e == pushed),
    {
        let longer = entries.push(pushed);
        if entries.contains(e) {
            let i = choose|i: int| 0 <= i < entries.len() && entries[i] == e;
            assert(longer[i] == e);
        }
        if e == pushed { assert(longer[entries.len() as int] == e); }
        if longer.contains(e) {
            let i = choose|i: int| 0 <= i < longer.len() && longer[i] == e;
            if i < entries.len() { assert(entries[i] == e); }
        }
    }
}

verus_fn! {
    fn holds_at(entries: &Vec<SetEntry>, at: usize, entry: SetEntry) -> (holds: bool);
    ensures { holds == (at < entries@.len() && entries@[at as int] == entry), }
    body {
        match entries.get(at) {
            Some(&held) => held.member == entry.member && held.tag == entry.tag,
            None => false,
        }
    }
}

verus_fn! {
    fn sorts_below(entries: &Vec<SetEntry>, at: usize, entry: SetEntry) -> (below: bool);
    ensures { below == (at < entries@.len() && entry_lt(entries@[at as int], entry)), }
    body {
        match entries.get(at) {
            Some(&held) => entry_before(held, entry),
            None => false,
        }
    }
}

verus_loop_fn! {
    /// One ascending walk over both sides, reading the base alongside.
    fn merge_ascending(base: &Vec<SetEntry>, target: &Vec<SetEntry>, source: &Vec<SetEntry>)
        -> (merged: Vec<SetEntry>);
    requires { ascending(base@), ascending(target@), ascending(source@), }
    ensures { is_merge(base@, target@, source@, merged@), }
    init {
        let mut merged: Vec<SetEntry> = Vec::new();
        let mut b: usize = 0;
        let mut t: usize = 0;
        let mut s: usize = 0;
    }
    while (t < target.len() || s < source.len())
    invariant {
        ascending(base@), ascending(target@), ascending(source@), ascending(merged@),
        b <= base@.len(), t <= target@.len(), s <= source@.len(),
        forall|i: int| #![trigger target@[i]] 0 <= i < t
            ==> read_past(target@[i], target@, t as int, source@, s as int),
        forall|j: int| #![trigger source@[j]] 0 <= j < s
            ==> read_past(source@[j], target@, t as int, source@, s as int),
        forall|k: int| #![trigger base@[k]] 0 <= k < b
            ==> read_past(base@[k], target@, t as int, source@, s as int),
        forall|k: int| #![trigger merged@[k]] 0 <= k < merged@.len()
            ==> read_past(merged@[k], target@, t as int, source@, s as int),
        forall|e: SetEntry| #[trigger] merged@.contains(e) == (merged_has(base@, target@, source@, e)
            && read_past(e, target@, t as int, source@, s as int)),
    }
    decreases { (base@.len() - b) + (target@.len() - t) + (source@.len() - s) }
    step {
        let next = match (target.get(t), source.get(s)) {
            (Some(&x), Some(&y)) => if entry_before(y, x) { y } else { x },
            (Some(&x), None) => x,
            (None, Some(&y)) => y,
            (None, None) => SetEntry { member: 0, tag: 0 },
        };
        if b < base.len() && sorts_below(base, b, next) {
            b += 1;
        } else {
            ghost_decl! { let ghost (old_merged, t0, s0) = (merged@, t as int, s as int); }
            let in_target = holds_at(target, t, next);
            let in_source = holds_at(source, s, next);
            let in_base = holds_at(base, b, next);
            verified! {
                lemma_front_decides(target@, t0, next);
                lemma_front_decides(source@, s0, next);
                lemma_front_decides(base@, b as int, next);
            }
            let keep = (in_target && in_source) || (in_target && !in_base) || (in_source && !in_base);
            if keep {
                merged.push(next);
            }
            if in_target {
                t += 1;
            }
            if in_source {
                s += 1;
            }
            verified! {
                assert forall|e: SetEntry| read_past(e, target@, t0, source@, s0) || e == next
                    implies #[trigger] read_past(e, target@, t as int, source@, s as int) by {
                    lemma_fronts_advance(target@, t0, t as int, source@, s0, s as int, next, e);
                }
                assert forall|e: SetEntry| #[trigger] merged@.contains(e)
                    == (merged_has(base@, target@, source@, e)
                        && read_past(e, target@, t as int, source@, s as int)) by {
                    if keep { lemma_push_contains(old_merged, next, e); }
                    if target@.contains(e) || source@.contains(e) {
                        if read_past(e, target@, t as int, source@, s as int) {
                            lemma_fronts_exact(target@, t0, t as int, source@, s0, s as int, next, e);
                        }
                    }
                }
            }
        }
    }
    after {
        merged
    }
}

verus_fn! {
    /// Merge one add-wins observed-remove set against its base, or `None`
    /// when a side does not list its adds strictly ascending.
    ///
    /// The merge keeps `(T ∩ S) ∪ (T \ B) ∪ (S \ B)`: an add either side made
    /// since the base stands, so a re-add beats a concurrent remove, and an
    /// add one side removed stays removed. Complexity: O(|B| + |T| + |S|).
    pub fn reconcile_additive_set(
        base: &Vec<SetEntry>,
        target: &Vec<SetEntry>,
        source: &Vec<SetEntry>,
    ) -> (merged: Option<Vec<SetEntry>>);
    ensures {
        match merged {
            Some(merged) => ascending(base@) && ascending(target@) && ascending(source@)
                && is_merge(base@, target@, source@, merged@),
            None => !(ascending(base@) && ascending(target@) && ascending(source@)),
        },
    }
    body {
        if is_ascending(base) && is_ascending(target) && is_ascending(source) {
            Some(merge_ascending(base, target, source))
        } else {
            None
        }
    }
}
