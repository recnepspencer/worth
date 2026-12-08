//! The commits one end reaches and the other does not.

use super::frontier::open;
use super::lca_walker::{begin, note_parents};
#[cfg(verus_keep_ghost)]
use super::lca_walker::{lemma_newest_is_reached, lists_parents, unavailable};
use super::RetainedHistory;
#[cfg(verus_keep_ghost)]
use super::{frontier::*, relation::*, walk_lemmas::*, walk_settlement::*};
use crate::Error;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// `Anc(head) \ Anc(below)`, newest first, and the commits read.
    #[derive(Debug, Clone, PartialEq, Eq)]
    // v2-guard: plain-data
    pub struct ExclusiveCommits {
        pub commits: Vec<u64>,
        pub visited: usize,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    pub open spec fn exclusive<H: RetainedHistory>(
        h: &H, head: u64, below: u64, commit: u64,
    ) -> bool {
        reaches(h, head, commit) && !reaches(h, below, commit)
    }

    /// `listed_so_far` is every exclusive commit the walk has passed.
    pub open spec fn collected<H: RetainedHistory>(
        h: &H, head: u64, below: u64, frontier: Seq<FrontierCommit>, listed_so_far: Seq<u64>,
    ) -> bool {
        forall|c: u64| #![trigger exclusive(h, head, below, c)]
            listed_so_far.contains(c) <==>
                exclusive(h, head, below, c) && passed(h, frontier, c)
    }

    proof fn lemma_collected_step<H: RetainedHistory>(
        h: &H, head: u64, below: u64,
        frontier: Seq<FrontierCommit>, found: Seq<u64>, after: Seq<FrontierCommit>,
        before: Seq<u64>, now: Seq<u64>,
    )
        requires
            topological(h),
            walking(h, head, below, frontier, found),
            frontier.len() > 0,
            collected(h, head, below, frontier, before),
            lists_parents(h, frontier.drop_last(), frontier.last(), after),
            now == if frontier.last().from_target && !frontier.last().from_source {
                before.push(frontier.last().commit)
            } else {
                before
            },
        ensures collected(h, head, below, after, now),
    {
        let newest = frontier.last();
        let rest = frontier.drop_last();
        let last = frontier.len() - 1;
        let c0 = newest.commit;
        assert(frontier[last] == newest);
        lemma_newest_is_exact(h, head, below, frontier, found);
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
        assert(!passed(h, frontier, c0));
        assert forall|c: u64| #![trigger exclusive(h, head, below, c)]
            now.contains(c) <==> exclusive(h, head, below, c) && passed(h, after, c) by {
            lemma_passed_stays(h, frontier, after, c);
            if c == c0 {
                if newest.from_target && !newest.from_source {
                    assert(now[before.len() as int] == c0);
                    assert(now.contains(c0));
                } else {
                    assert(now == before);
                }
            } else {
                lemma_push_keeps(before, c0, c);
                if exclusive(h, head, below, c) && passed(h, after, c) {
                    lemma_passed_before(h, head, below, frontier, found, after, c);
                }
            }
        }
    }

    proof fn lemma_push_keeps(before: Seq<u64>, pushed: u64, c: u64)
        requires c != pushed,
        ensures before.push(pushed).contains(c) == before.contains(c),
    {
        let after = before.push(pushed);
        if before.contains(c) {
            let i = choose|i: int| 0 <= i < before.len() && before[i] == c;
            assert(after[i] == c);
        }
        if after.contains(c) {
            let i = choose|i: int| 0 <= i < after.len() && after[i] == c;
            assert(before[i] == c);
        }
    }

    /// What a walk has passed stays passed once everything listed is older.
    proof fn lemma_passed_stays<H: RetainedHistory>(
        h: &H, frontier: Seq<FrontierCommit>, after: Seq<FrontierCommit>, c: u64,
    )
        requires
            frontier.len() > 0,
            forall|i: int| #![trigger after[i]]
                0 <= i < after.len() ==> older(after[i], frontier.last()),
        ensures passed(h, frontier, c) ==> passed(h, after, c),
    {
        if passed(h, frontier, c) {
            let last = frontier.len() - 1;
            assert(frontier[last] == frontier.last());
            assert forall|i: int| #![trigger after[i]] 0 <= i < after.len() implies
                after[i].generation < h.generation(c)
                || (after[i].generation == h.generation(c) && after[i].commit < c) by {
                assert(older(after[i], frontier[last]));
            }
        }
    }

    /// Once nothing open is listed, every exclusive commit has been passed.
    proof fn lemma_collected_whole<H: RetainedHistory>(
        h: &H, head: u64, below: u64,
        frontier: Seq<FrontierCommit>, found: Seq<u64>, listed_so_far: Seq<u64>,
    )
        requires
            walking(h, head, below, frontier, found),
            collected(h, head, below, frontier, listed_so_far),
            forall|i: int| #![trigger frontier[i]]
                0 <= i < frontier.len() ==> frontier[i].below_common,
        ensures
            forall|c: u64| #![trigger exclusive(h, head, below, c)]
                listed_so_far.contains(c) <==> exclusive(h, head, below, c),
    {
        assert forall|c: u64| #![trigger exclusive(h, head, below, c)]
            exclusive(h, head, below, c) implies passed(h, frontier, c) by {
            if !passed(h, frontier, c) {
                let i = lemma_leading_entry(h, head, below, frontier, found, c);
                lemma_behind_below(h, head, below, frontier, found, i, c);
                let above = choose|above: u64| #![trigger reaches(h, above, c)]
                    common(h, head, below, above) && above != c && reaches(h, above, c);
                lemma_reaches_transitive(h, below, above, c);
            }
        }
    }

    proof fn lemma_collected_begins<H: RetainedHistory>(
        h: &H, head: u64, below: u64, frontier: Seq<FrontierCommit>,
    )
        requires walking(h, head, below, frontier, Seq::<u64>::empty()),
            forall|c: u64| #![trigger reaches(h, head, c)]
                reaches(h, head, c) ==> !passed(h, frontier, c),
        ensures collected(h, head, below, frontier, Seq::<u64>::empty()),
    {}
}

dag_loop_fn! {
    /// Every commit `head` reaches and `below` does not, newest first.
    ///
    /// Commits are read newest generation first. The walk stops once everything
    /// listed lies below a common ancestor, so shared history is not read.
    ///
    /// Complexity: O(commits newer than the oldest merge base), at most `budget`.
    pub fn exclusive_commits[<H: RetainedHistory>](
        history: &H, head: u64, below: u64, budget: usize,
    ) -> (walked: Result<ExclusiveCommits, Error>);
    requires { topological(history), }
    ensures {
        match walked {
            Ok(range) => range.visited <= budget
                && forall|c: u64| #![trigger exclusive(history, head, below, c)]
                    range.commits@.contains(c) <==> exclusive(history, head, below, c),
            Err(Error::HistoryUnavailable { missing }) =>
                unavailable(history, head, below, missing),
            Err(Error::EmptyIntersection) => false,
            Err(Error::WalkBudgetExhausted) => true,
            Err(_) => false,
        },
    }
    init {
        let mut frontier = match begin(history, head, below) {
            Ok(frontier) => frontier,
            Err(denial) => return Err(denial),
        };
        let mut commits: Vec<u64> = Vec::new();
        let mut visited: usize = 0;
        verified! {
            assert forall|c: u64| #![trigger reaches(history, head, c)]
                reaches(history, head, c) implies !passed(history, frontier@, c) by {
                lemma_behind_is_not_passed(history, frontier@, head, c);
            }
            lemma_collected_begins(history, head, below, frontier@);
        }
    }
    while (open(&frontier))
    invariant {
        topological(history),
        visited <= budget,
        exists|found: Seq<u64>| #[trigger] walking(history, head, below, frontier@, found),
        collected(history, head, below, frontier@, commits@),
        from_an_end(frontier@),
    }
    decreases { budget - visited }
    step {
        if visited >= budget {
            return Err(Error::WalkBudgetExhausted);
        }
        visited += 1;
        let before = frontier;
        let mut rest = before;
        let newest = match rest.pop() {
            Some(newest) => newest,
            None => return Err(Error::WalkBudgetExhausted),
        };
        verified! {
            assert(before@.last() == newest);
            assert(rest@ =~= before@.drop_last());
            assert(before@[before@.len() - 1] == newest);
            assert(from_an_end(rest@)) by {
                assert forall|i: int| #![trigger rest@[i]] 0 <= i < rest@.len() implies
                    rest@[i].from_target || rest@[i].from_source by {
                    assert(rest@[i] == before@[i]);
                }
            }
        }
        frontier = match note_parents(history, rest, newest) {
            Ok(after) => after,
            Err(denial) => {
                verified! {
                    if let Error::HistoryUnavailable { missing } = denial {
                        let found = choose|found: Seq<u64>|
                            walking(history, head, below, before@, found);
                        lemma_newest_is_reached(history, head, below, before@, found, missing);
                    }
                }
                return Err(denial);
            }
        };
        verified! {
            let found = choose|found: Seq<u64>| walking(history, head, below, before@, found);
            let after = if newest.from_target && newest.from_source && !newest.below_common {
                found.push(newest.commit)
            } else {
                found
            };
            lemma_step(history, head, below, before@, found, frontier@, after);
            lemma_collected_step(
                history, head, below, before@, found, frontier@, commits@,
                if newest.from_target && !newest.from_source {
                    commits@.push(newest.commit)
                } else {
                    commits@
                });
        }
        if newest.from_target && !newest.from_source {
            commits.push(newest.commit);
        }
    }
    after {
        verified! {
            let found = choose|found: Seq<u64>| walking(history, head, below, frontier@, found);
            lemma_collected_whole(history, head, below, frontier@, found, commits@);
        }
        Ok(ExclusiveCommits { commits, visited })
    }
}
