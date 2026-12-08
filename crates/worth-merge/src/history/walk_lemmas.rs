//! What a walk keeps true at every step.

use super::frontier::*;
use super::relation::*;
use super::RetainedHistory;
use vstd::prelude::*;

verus! {

/// `commit` is newer than everything still listed.
pub open spec fn passed<H: RetainedHistory>(
    h: &H, frontier: Seq<FrontierCommit>, commit: u64,
) -> bool {
    forall|i: int| #![trigger frontier[i]] 0 <= i < frontier.len() ==>
        frontier[i].generation < h.generation(commit)
        || (frontier[i].generation == h.generation(commit) && frontier[i].commit < commit)
}

/// What a mark says about a commit.
pub open spec fn holds<H: RetainedHistory>(
    h: &H, target: u64, source: u64, commit: u64, mark: Mark,
) -> bool {
    match mark {
        Mark::Target => reaches(h, target, commit),
        Mark::Source => reaches(h, source, commit),
        Mark::Below => below_common(h, target, source, commit),
    }
}

/// The frontier leads to every commit a mark holds of and the walk has not passed.
pub open spec fn leads<H: RetainedHistory>(
    h: &H, frontier: Seq<FrontierCommit>, commit: u64, mark: Mark,
) -> bool {
    exists|from: u64| #![trigger marked(frontier, from, mark)]
        marked(frontier, from, mark) && reaches(h, from, commit)
}

pub open spec fn walking<H: RetainedHistory>(
    h: &H, target: u64, source: u64, frontier: Seq<FrontierCommit>, found: Seq<u64>,
) -> bool {
    &&& in_order(frontier)
    &&& exact_generations(h, frontier)
    &&& forall|c: u64, m: Mark| #![trigger marked(frontier, c, m)]
        marked(frontier, c, m) ==> holds(h, target, source, c, m)
    &&& forall|c: u64| #![trigger reaches(h, target, c)] reaches(h, target, c) ==>
        passed(h, frontier, c) || leads(h, frontier, c, Mark::Target)
    &&& forall|c: u64| #![trigger reaches(h, source, c)] reaches(h, source, c) ==>
        passed(h, frontier, c) || leads(h, frontier, c, Mark::Source)
    &&& forall|above: u64, c: u64| #![trigger common(h, target, source, above), reaches(h, above, c)]
        passed(h, frontier, above) && common(h, target, source, above)
        && above != c && reaches(h, above, c) ==>
            passed(h, frontier, c) || leads(h, frontier, c, Mark::Below)
    &&& forall|i: int| #![trigger found[i]] 0 <= i < found.len() ==>
        maximal_common(h, target, source, found[i])
    &&& forall|c: u64| #![trigger maximal_common(h, target, source, c)]
        maximal_common(h, target, source, c) && passed(h, frontier, c) ==> found.contains(c)
}

/// Every listed commit came from one end or the other.
pub open spec fn from_an_end(frontier: Seq<FrontierCommit>) -> bool {
    forall|i: int| #![trigger frontier[i]] 0 <= i < frontier.len() ==>
        frontier[i].from_target || frontier[i].from_source
}

pub proof fn lemma_note_from_an_end(
    before: Seq<FrontierCommit>, entry: FrontierCommit, after: Seq<FrontierCommit>,
)
    requires
        in_order(after), noted(before, entry, after), from_an_end(before),
        forall|i: int, j: int| #![trigger after[i], after[j]]
            0 <= i < after.len() && 0 <= j < after.len() && after[i].commit == after[j].commit
                ==> after[i].generation == after[j].generation,
        entry.from_target || entry.from_source,
    ensures from_an_end(after),
{
    assert forall|i: int| #![trigger after[i]] 0 <= i < after.len() implies
        after[i].from_target || after[i].from_source by {
        let c = after[i].commit;
        assert(listed(after, c));
        let m = if listed(before, c) {
            let j = choose|j: int| #![trigger before[j]]
                0 <= j < before.len() && before[j].commit == c;
            let m = if before[j].from_target { Mark::Target } else { Mark::Source };
            assert(bears(before[j], m));
            assert(marked(before, c, m));
            m
        } else if entry.from_target {
            Mark::Target
        } else {
            Mark::Source
        };
        assert(bears(entry, m) || marked(before, c, m));
        assert(marked(after, c, m));
        let k = choose|k: int| #![trigger after[k]]
            0 <= k < after.len() && after[k].commit == c && bears(after[k], m);
        if k < i { assert(older(after[k], after[i])); }
        if i < k { assert(older(after[i], after[k])); }
        assert(bears(after[i], m));
    }
}

/// What the frontier leads to through one commit, it reaches at that commit
/// only if it is that commit.
pub proof fn lemma_newest_is_led_to<H: RetainedHistory>(
    h: &H, frontier: Seq<FrontierCommit>, commit: u64, mark: Mark,
)
    requires
        in_order(frontier), exact_generations(h, frontier),
        frontier.len() > 0, frontier.last().commit == commit,
        leads(h, frontier, commit, mark),
    ensures bears(frontier.last(), mark),
{
    let from = choose|from: u64| #![trigger marked(frontier, from, mark)]
        marked(frontier, from, mark) && reaches(h, from, commit);
    let i = choose|i: int| #![trigger frontier[i]]
        0 <= i < frontier.len() && frontier[i].commit == from && bears(frontier[i], mark);
    let last = frontier.len() - 1;
    lemma_reaches_is_older(h, from, commit);
    if i < last { assert(older(frontier[i], frontier[last])); }
}

/// The newest listed commit bears exactly the marks that hold of it.
pub proof fn lemma_newest_is_exact<H: RetainedHistory>(
    h: &H, target: u64, source: u64, frontier: Seq<FrontierCommit>, found: Seq<u64>,
)
    requires
        walking(h, target, source, frontier, found),
        frontier.len() > 0,
    ensures
        frontier.last().from_target == reaches(h, target, frontier.last().commit),
        frontier.last().from_source == reaches(h, source, frontier.last().commit),
        frontier.last().below_common == below_common(h, target, source, frontier.last().commit),
{
    let newest = frontier.last();
    let last = frontier.len() - 1;
    let c = newest.commit;
    assert(frontier[last] == newest);
    assert(!passed(h, frontier, c));
    assert forall|m: Mark| #[trigger] bears(newest, m) implies holds(h, target, source, c, m) by {
        assert(marked(frontier, c, m));
    }
    assert(bears(newest, Mark::Target) ==> holds(h, target, source, c, Mark::Target));
    assert(bears(newest, Mark::Source) ==> holds(h, target, source, c, Mark::Source));
    assert(bears(newest, Mark::Below) ==> holds(h, target, source, c, Mark::Below));
    if reaches(h, target, c) { lemma_newest_is_led_to(h, frontier, c, Mark::Target); }
    if reaches(h, source, c) { lemma_newest_is_led_to(h, frontier, c, Mark::Source); }
    if below_common(h, target, source, c) {
        let above = choose|above: u64| #![trigger reaches(h, above, c)]
            common(h, target, source, above) && above != c && reaches(h, above, c);
        lemma_reaches_is_older(h, above, c);
        assert(passed(h, frontier, above)) by {
            assert forall|i: int| #![trigger frontier[i]] 0 <= i < frontier.len() implies
                frontier[i].generation < h.generation(above) by {
                if i < last { assert(older(frontier[i], frontier[last])); }
            }
        }
        lemma_newest_is_led_to(h, frontier, c, Mark::Below);
    }
}

/// A commit still listed or behind one listed has not been passed.
pub proof fn lemma_behind_is_not_passed<H: RetainedHistory>(
    h: &H, frontier: Seq<FrontierCommit>, from: u64, commit: u64,
)
    requires
        exact_generations(h, frontier), listed(frontier, from), reaches(h, from, commit),
    ensures !passed(h, frontier, commit),
{
    let i = choose|i: int| #![trigger frontier[i]]
        0 <= i < frontier.len() && frontier[i].commit == from;
    lemma_reaches_is_older(h, from, commit);
    assert(frontier[i].generation >= h.generation(commit));
}

/// Everything a listed commit led to is still led to by `after`, or is the
/// commit just read.
pub proof fn lemma_leads_after<H: RetainedHistory>(
    h: &H, frontier: Seq<FrontierCommit>, after: Seq<FrontierCommit>, c: u64, m: Mark,
    carried: bool,
)
    requires
        frontier.len() > 0,
        leads(h, frontier, c, m),
        forall|x: u64| #![trigger marked(frontier.drop_last(), x, m)]
            marked(frontier.drop_last(), x, m) ==> marked(after, x, m),
        bears(frontier.last(), m) ==> carried,
        carried ==> forall|p: u64| #![trigger is_parent(h, frontier.last().commit, p)]
            is_parent(h, frontier.last().commit, p) ==> marked(after, p, m),
    ensures c == frontier.last().commit || leads(h, after, c, m),
{
    let newest = frontier.last();
    let from = choose|from: u64| #![trigger marked(frontier, from, m)]
        marked(frontier, from, m) && reaches(h, from, c);
    let i = choose|i: int| #![trigger frontier[i]]
        0 <= i < frontier.len() && frontier[i].commit == from && bears(frontier[i], m);
    if i < frontier.len() - 1 {
        assert(frontier.drop_last()[i] == frontier[i]);
        assert(marked(frontier.drop_last(), from, m));
    } else if c != newest.commit {
        let p = lemma_reaches_through_parent(h, newest.commit, c);
        assert(marked(after, p, m));
    }
}

/// Reading the newest listed commit and listing its parents keeps the walk.
pub proof fn lemma_step<H: RetainedHistory>(
    h: &H, target: u64, source: u64,
    frontier: Seq<FrontierCommit>, found: Seq<u64>,
    after: Seq<FrontierCommit>, found_after: Seq<u64>,
)
    requires
        topological(h),
        walking(h, target, source, frontier, found),
        frontier.len() > 0,
        in_order(after), exact_generations(h, after),
        ({
            let newest = frontier.last();
            let both = newest.from_target && newest.from_source;
            let carries = |m: Mark| match m {
                Mark::Target => newest.from_target,
                Mark::Source => newest.from_source,
                Mark::Below => newest.below_common || both,
            };
            &&& forall|c: u64| #![trigger listed(after, c)] listed(after, c) <==>
                listed(frontier.drop_last(), c) || is_parent(h, newest.commit, c)
            &&& forall|c: u64, m: Mark| #![trigger marked(after, c, m)] marked(after, c, m) <==>
                marked(frontier.drop_last(), c, m)
                || (is_parent(h, newest.commit, c) && carries(m))
            &&& found_after == if both && !newest.below_common {
                found.push(newest.commit)
            } else {
                found
            }
        }),
    ensures walking(h, target, source, after, found_after),
{
    let newest = frontier.last();
    let rest = frontier.drop_last();
    let last = frontier.len() - 1;
    let c0 = newest.commit;
    let both = newest.from_target && newest.from_source;
    assert(frontier[last] == newest);
    lemma_newest_is_exact(h, target, source, frontier, found);

    // Every listed commit is older than the one just read.
    assert forall|i: int| #![trigger after[i]] 0 <= i < after.len() implies
        older(after[i], newest) by {
        assert(listed(after, after[i].commit));
        if listed(rest, after[i].commit) {
            let j = choose|j: int| #![trigger rest[j]]
                0 <= j < rest.len() && rest[j].commit == after[i].commit;
            assert(rest[j] == frontier[j]);
            assert(older(frontier[j], frontier[last]));
        } else {
            lemma_parent_reaches(h, c0, after[i].commit);
        }
    }
    assert(passed(h, after, c0));
    // What had been passed stays passed.
    assert forall|c: u64| passed(h, frontier, c) implies passed(h, after, c) by {
        assert(older(newest, newest) == false);
        assert(frontier[last].generation < h.generation(c)
            || (frontier[last].generation == h.generation(c) && frontier[last].commit < c));
        assert forall|i: int| #![trigger after[i]] 0 <= i < after.len() implies
            after[i].generation < h.generation(c)
            || (after[i].generation == h.generation(c) && after[i].commit < c) by {
            assert(older(after[i], newest));
        }
    }
    // Every mark is still true.
    assert forall|c: u64, m: Mark| #![trigger marked(after, c, m)]
        marked(after, c, m) implies holds(h, target, source, c, m) by {
        if marked(rest, c, m) {
            let i = choose|i: int| #![trigger rest[i]]
                0 <= i < rest.len() && rest[i].commit == c && bears(rest[i], m);
            assert(frontier[i] == rest[i]);
            assert(marked(frontier, c, m));
        } else {
            lemma_parent_reaches(h, c0, c);
            match m {
                Mark::Target => lemma_reaches_transitive(h, target, c0, c),
                Mark::Source => lemma_reaches_transitive(h, source, c0, c),
                Mark::Below => {
                    if both {
                        assert(common(h, target, source, c0));
                        assert(c0 != c && reaches(h, c0, c));
                    } else {
                        let above = choose|above: u64| #![trigger reaches(h, above, c0)]
                            common(h, target, source, above) && above != c0
                            && reaches(h, above, c0);
                        lemma_reaches_transitive(h, above, c0, c);
                        lemma_reaches_is_older(h, above, c0);
                        lemma_reaches_is_older(h, c0, c);
                    }
                }
            }
        }
    }
    // A commit passed only now is the one just read.
    assert forall|c: u64| #![trigger reaches(h, target, c)] reaches(h, target, c) implies
        passed(h, after, c) || leads(h, after, c, Mark::Target) by {
        if !passed(h, frontier, c) {
            lemma_leads_after(h, frontier, after, c, Mark::Target, newest.from_target);
        }
    }
    assert forall|c: u64| #![trigger reaches(h, source, c)] reaches(h, source, c) implies
        passed(h, after, c) || leads(h, after, c, Mark::Source) by {
        if !passed(h, frontier, c) {
            lemma_leads_after(h, frontier, after, c, Mark::Source, newest.from_source);
        }
    }
    assert forall|above: u64, c: u64|
        #![trigger common(h, target, source, above), reaches(h, above, c)]
        passed(h, after, above) && common(h, target, source, above)
        && above != c && reaches(h, above, c) implies
            passed(h, after, c) || leads(h, after, c, Mark::Below) by {
        if above == c0 {
            let p = lemma_reaches_through_parent(h, c0, c);
            assert(marked(after, p, Mark::Below));
        } else {
            lemma_passed_before(h, target, source, frontier, found, after, above);
            if !passed(h, frontier, c) {
                lemma_leads_after(
                    h, frontier, after, c, Mark::Below, newest.below_common || both);
            }
        }
    }
    // The answers found are exactly the maximal commits passed.
    assert forall|i: int| #![trigger found_after[i]] 0 <= i < found_after.len() implies
        maximal_common(h, target, source, found_after[i]) by {
        if i < found.len() { assert(found_after[i] == found[i]); }
    }
    assert forall|c: u64| #![trigger maximal_common(h, target, source, c)]
        maximal_common(h, target, source, c) && passed(h, after, c) implies
            found_after.contains(c) by {
        if c == c0 {
            assert(found_after[found.len() as int] == c0);
        } else {
            lemma_passed_before(h, target, source, frontier, found, after, c);
            let i = choose|i: int| 0 <= i < found.len() && found[i] == c;
            assert(found_after[i] == c);
        }
    }
}

/// A common ancestor passed after a step was the commit read, or passed before.
pub proof fn lemma_passed_before<H: RetainedHistory>(
    h: &H, target: u64, source: u64, frontier: Seq<FrontierCommit>, found: Seq<u64>,
    after: Seq<FrontierCommit>, c: u64,
)
    requires
        walking(h, target, source, frontier, found),
        frontier.len() > 0,
        exact_generations(h, after),
        passed(h, after, c),
        reaches(h, target, c),
        c != frontier.last().commit,
        forall|x: u64| #![trigger listed(after, x)] listed(after, x) <==>
            listed(frontier.drop_last(), x) || is_parent(h, frontier.last().commit, x),
    ensures passed(h, frontier, c),
{
    if !passed(h, frontier, c) {
        let newest = frontier.last();
        let rest = frontier.drop_last();
        assert(leads(h, frontier, c, Mark::Target));
        let from = choose|from: u64| #![trigger marked(frontier, from, Mark::Target)]
            marked(frontier, from, Mark::Target) && reaches(h, from, c);
        let i = choose|i: int| #![trigger frontier[i]]
            0 <= i < frontier.len() && frontier[i].commit == from
            && bears(frontier[i], Mark::Target);
        if i < frontier.len() - 1 {
            assert(rest[i] == frontier[i]);
            assert(listed(rest, from));
            lemma_behind_is_not_passed(h, after, from, c);
        } else {
            let p = lemma_reaches_through_parent(h, newest.commit, c);
            assert(listed(after, p));
            lemma_behind_is_not_passed(h, after, p, c);
        }
    }
}

}
