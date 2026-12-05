//! Why a walk that has settled answers exactly the maximal ancestors.

use super::frontier::*;
use super::relation::*;
use super::walk_lemmas::*;
use super::RetainedHistory;
use vstd::prelude::*;

verus! {

/// What a listed commit that lies below an answer leads to lies below it too.
pub proof fn lemma_behind_below<H: RetainedHistory>(
    h: &H, target: u64, source: u64, frontier: Seq<FrontierCommit>, found: Seq<u64>,
    i: int, commit: u64,
)
    requires
        walking(h, target, source, frontier, found),
        0 <= i < frontier.len(),
        frontier[i].below_common,
        reaches(h, frontier[i].commit, commit),
    ensures below_common(h, target, source, commit),
{
    let from = frontier[i].commit;
    assert(bears(frontier[i], Mark::Below));
    assert(marked(frontier, from, Mark::Below));
    assert(holds(h, target, source, from, Mark::Below));
    let above = choose|above: u64| #![trigger reaches(h, above, from)]
        common(h, target, source, above) && above != from && reaches(h, above, from);
    lemma_reaches_transitive(h, above, from, commit);
    lemma_reaches_is_older(h, above, from);
    lemma_reaches_is_older(h, from, commit);
}

/// The listed commit that leads to a common ancestor not yet passed.
pub proof fn lemma_leading_entry<H: RetainedHistory>(
    h: &H, target: u64, source: u64, frontier: Seq<FrontierCommit>, found: Seq<u64>, commit: u64,
) -> (i: int)
    requires
        walking(h, target, source, frontier, found),
        reaches(h, target, commit),
        !passed(h, frontier, commit),
    ensures
        0 <= i < frontier.len(),
        reaches(h, frontier[i].commit, commit),
{
    assert(leads(h, frontier, commit, Mark::Target));
    let from = choose|from: u64| #![trigger marked(frontier, from, Mark::Target)]
        marked(frontier, from, Mark::Target) && reaches(h, from, commit);
    choose|i: int| #![trigger frontier[i]]
        0 <= i < frontier.len() && frontier[i].commit == from && bears(frontier[i], Mark::Target)
}

/// Once nothing open is listed, every maximal commit has been found.
pub proof fn lemma_settled<H: RetainedHistory>(
    h: &H, target: u64, source: u64, frontier: Seq<FrontierCommit>, found: Seq<u64>,
)
    requires
        walking(h, target, source, frontier, found),
        forall|i: int| #![trigger frontier[i]]
            0 <= i < frontier.len() ==> frontier[i].below_common,
    ensures
        forall|c: u64| #![trigger maximal_common(h, target, source, c)]
            maximal_common(h, target, source, c) <==> found.contains(c),
{
    assert forall|c: u64| #![trigger maximal_common(h, target, source, c)]
        maximal_common(h, target, source, c) implies found.contains(c) by {
        if !passed(h, frontier, c) {
            let i = lemma_leading_entry(h, target, source, frontier, found, c);
            lemma_behind_below(h, target, source, frontier, found, i, c);
        }
    }
    assert forall|c: u64| #![trigger maximal_common(h, target, source, c)]
        found.contains(c) implies maximal_common(h, target, source, c) by {
        let i = choose|i: int| 0 <= i < found.len() && found[i] == c;
        assert(found[i] == c);
    }
}

/// A maximal commit is among the answers once the last open commit is read.
proof fn lemma_found_at_last<H: RetainedHistory>(
    h: &H, target: u64, source: u64,
    frontier: Seq<FrontierCommit>, found: Seq<u64>, commit: u64,
)
    requires
        walking(h, target, source, frontier, found),
        frontier.len() > 0,
        common(h, target, source, frontier.last().commit),
        forall|i: int| #![trigger frontier[i]]
            0 <= i < frontier.len() - 1 ==> frontier[i].below_common,
        maximal_common(h, target, source, commit),
    ensures found.contains(commit) || commit == frontier.last().commit,
{
    if !passed(h, frontier, commit) {
        let i = lemma_leading_entry(h, target, source, frontier, found, commit);
        if i < frontier.len() - 1 {
            lemma_behind_below(h, target, source, frontier, found, i, commit);
        } else {
            assert(frontier[i] == frontier.last());
        }
    }
}

/// Reading the last open commit settles the walk: what it leads to lies below
/// the answer it is, or below one already found.
pub proof fn lemma_settled_at_last<H: RetainedHistory>(
    h: &H, target: u64, source: u64,
    frontier: Seq<FrontierCommit>, found: Seq<u64>, found_after: Seq<u64>,
)
    requires
        walking(h, target, source, frontier, found),
        frontier.len() > 0,
        frontier.last().from_target && frontier.last().from_source,
        forall|i: int| #![trigger frontier[i]]
            0 <= i < frontier.len() - 1 ==> frontier[i].below_common,
        found_after == if frontier.last().below_common {
            found
        } else {
            found.push(frontier.last().commit)
        },
    ensures
        forall|c: u64| #![trigger maximal_common(h, target, source, c)]
            maximal_common(h, target, source, c) <==> found_after.contains(c),
{
    let newest = frontier.last();
    let c0 = newest.commit;
    lemma_newest_is_exact(h, target, source, frontier, found);
    if !newest.below_common { assert(found_after[found.len() as int] == c0); }
    assert forall|c: u64| #![trigger maximal_common(h, target, source, c)]
        maximal_common(h, target, source, c) implies found_after.contains(c) by {
        lemma_found_at_last(h, target, source, frontier, found, c);
        if found.contains(c) {
            let i = choose|i: int| 0 <= i < found.len() && found[i] == c;
            assert(found_after[i] == c);
        }
    }
    assert forall|c: u64| #![trigger maximal_common(h, target, source, c)]
        found_after.contains(c) implies maximal_common(h, target, source, c) by {
        let i = choose|i: int| 0 <= i < found_after.len() && found_after[i] == c;
        if i < found.len() {
            assert(found[i] == c);
        } else {
            assert(c == c0 && !newest.below_common);
        }
    }
}

}
