//! The exact maximal common ancestors of two commits.

use super::frontier::{note, open, FrontierCommit};
#[cfg(verus_keep_ghost)]
use super::{frontier::*, relation::*, walk_lemmas::*, walk_settlement::*};
use super::{RetainedHistory, WalkDenial};
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// Every maximal common ancestor, newest first, and the commits read.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct MergeBases {
        pub commits: Vec<u64>,
        pub visited: usize,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    /// The commits `frontier` lists after the parents of `newest`.
    pub open spec fn lists_parents<H: RetainedHistory>(
        h: &H, rest: Seq<FrontierCommit>, newest: FrontierCommit, after: Seq<FrontierCommit>,
    ) -> bool {
        let both = newest.from_target && newest.from_source;
        let carries = |m: Mark| match m {
            Mark::Target => newest.from_target,
            Mark::Source => newest.from_source,
            Mark::Below => newest.below_common || both,
        };
        &&& in_order(after)
        &&& exact_generations(h, after)
        &&& forall|c: u64| #![trigger listed(after, c)]
            listed(after, c) <==> listed(rest, c) || is_parent(h, newest.commit, c)
        &&& forall|c: u64, m: Mark| #![trigger marked(after, c, m)] marked(after, c, m) <==>
            marked(rest, c, m) || (is_parent(h, newest.commit, c) && carries(m))
    }

    /// A commit either one reaches is not retained.
    pub open spec fn unavailable<H: RetainedHistory>(
        h: &H, target: u64, source: u64, missing: u64,
    ) -> bool {
        (reaches(h, target, missing) || reaches(h, source, missing)) && !h.retained(missing)
    }
}

dag_fn! {
    /// List one parent with the marks of the commit it is a parent of.
    fn note_parent[<H: RetainedHistory>](
        history: &H, frontier: Vec<FrontierCommit>, newest: FrontierCommit, parent: Option<u64>,
    ) -> (noted_parent: Result<Vec<FrontierCommit>, WalkDenial>);
    requires {
        in_order(frontier@),
        exact_generations(history, frontier@),
        from_an_end(frontier@),
        newest.from_target || newest.from_source,
    }
    ensures {
        match noted_parent {
            Ok(after) => in_order(after@) && exact_generations(history, after@)
                && from_an_end(after@)
                && match parent {
                    None => after@ == frontier@,
                    Some(parent) => noted(frontier@, FrontierCommit {
                        generation: history.generation(parent),
                        commit: parent,
                        from_target: newest.from_target,
                        from_source: newest.from_source,
                        below_common: newest.below_common
                            || (newest.from_target && newest.from_source),
                    }, after@),
                },
            Err(denial) => parent is Some
                && denial == (WalkDenial::HistoryUnavailable { missing: parent.unwrap() })
                && !history.retained(parent.unwrap()),
        },
    }
    body {
        let Some(parent) = parent else {
            return Ok(frontier);
        };
        let Some(read) = history.read(parent) else {
            return Err(WalkDenial::HistoryUnavailable { missing: parent });
        };
        let entry = FrontierCommit {
            generation: read.generation,
            commit: parent,
            from_target: newest.from_target,
            from_source: newest.from_source,
            below_common: newest.below_common || (newest.from_target && newest.from_source),
        };
        let after = note(frontier, entry);
        verified! { lemma_note_from_an_end(frontier@, entry, after@); }
        Ok(after)
    }
}

dag_fn! {
    /// List both parents of `newest`, or name the one that is not retained.
    pub(super) fn note_parents[<H: RetainedHistory>](
        history: &H, rest: Vec<FrontierCommit>, newest: FrontierCommit,
    ) -> (listed_parents: Result<Vec<FrontierCommit>, WalkDenial>);
    requires {
        in_order(rest@),
        exact_generations(history, rest@),
        from_an_end(rest@),
        newest.from_target || newest.from_source,
        topological(history),
    }
    ensures {
        match listed_parents {
            Ok(after) => lists_parents(history, rest@, newest, after@) && from_an_end(after@),
            Err(WalkDenial::HistoryUnavailable { missing }) =>
                !history.retained(missing) && reaches(history, newest.commit, missing),
            Err(_) => false,
        },
    }
    body {
        let Some(read) = history.read(newest.commit) else {
            verified! { assert(reaches(history, newest.commit, newest.commit)); }
            return Err(WalkDenial::HistoryUnavailable { missing: newest.commit });
        };
        let mainline = match note_parent(history, rest, newest, read.mainline) {
            Ok(mainline) => mainline,
            Err(denial) => {
                verified! { lemma_parent_reaches(history, newest.commit, read.mainline.unwrap()); }
                return Err(denial);
            }
        };
        match note_parent(history, mainline, newest, read.source) {
            Ok(both) => Ok(both),
            Err(denial) => {
                verified! { lemma_parent_reaches(history, newest.commit, read.source.unwrap()); }
                Err(denial)
            }
        }
    }
}

dag_fn! {
    /// List the two commits the walk starts from.
    pub(super) fn begin[<H: RetainedHistory>](history: &H, target: u64, source: u64)
        -> (begun: Result<Vec<FrontierCommit>, WalkDenial>);
    ensures {
        match begun {
            Ok(frontier) => walking(history, target, source, frontier@, Seq::<u64>::empty())
                && from_an_end(frontier@) && listed(frontier@, target),
            Err(WalkDenial::HistoryUnavailable { missing }) =>
                unavailable(history, target, source, missing),
            Err(_) => false,
        },
    }
    body {
        verified! {
            assert(reaches(history, target, target));
            assert(reaches(history, source, source));
        }
        let Some(target_read) = history.read(target) else {
            return Err(WalkDenial::HistoryUnavailable { missing: target });
        };
        let Some(source_read) = history.read(source) else {
            return Err(WalkDenial::HistoryUnavailable { missing: source });
        };
        let empty: Vec<FrontierCommit> = Vec::new();
        let first = FrontierCommit {
            generation: target_read.generation,
            commit: target,
            from_target: true,
            from_source: false,
            below_common: false,
        };
        let one = note(empty, first);
        let second = FrontierCommit {
            generation: source_read.generation,
            commit: source,
            from_target: false,
            from_source: true,
            below_common: false,
        };
        verified! {
            assert(exact_generations(history, one@));
            lemma_note_from_an_end(empty@, first, one@);
        }
        let both = note(one, second);
        verified! {
            lemma_note_from_an_end(one@, second, both@);
            lemma_begun(history, target, source, empty@, one@, both@);
        }
        Ok(both)
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    #[verifier::spinoff_prover]
    proof fn lemma_begun<H: RetainedHistory>(
        h: &H, target: u64, source: u64,
        empty: Seq<FrontierCommit>, one: Seq<FrontierCommit>, both: Seq<FrontierCommit>,
    )
        requires
            empty.len() == 0,
            in_order(both),
            exact_generations(h, both),
            noted(empty, FrontierCommit {
                generation: h.generation(target), commit: target,
                from_target: true, from_source: false, below_common: false,
            }, one),
            noted(one, FrontierCommit {
                generation: h.generation(source), commit: source,
                from_target: false, from_source: true, below_common: false,
            }, both),
        ensures walking(h, target, source, both, Seq::<u64>::empty()),
    {
        assert(marked(both, target, Mark::Target));
        assert(marked(both, source, Mark::Source));
        assert forall|c: u64, m: Mark| #![trigger marked(both, c, m)]
            marked(both, c, m) implies holds(h, target, source, c, m) by {
            assert(!marked(empty, c, m));
            if marked(one, c, m) {
                assert(c == target && m == Mark::Target);
                assert(reaches(h, target, target));
            } else {
                assert(c == source && m == Mark::Source);
                assert(reaches(h, source, source));
            }
        }
        // Nothing has been passed: each commit is listed or behind one listed.
        assert forall|c: u64| #![trigger reaches(h, target, c)] reaches(h, target, c) implies
            !passed(h, both, c) && leads(h, both, c, Mark::Target) by {
            lemma_behind_is_not_passed(h, both, target, c);
        }
        assert forall|c: u64| #![trigger reaches(h, source, c)] reaches(h, source, c) implies
            !passed(h, both, c) && leads(h, both, c, Mark::Source) by {
            lemma_behind_is_not_passed(h, both, source, c);
        }
        assert(listed(both, target));
        assert(listed(both, source));
        assert forall|c: u64| common(h, target, source, c) implies
            !(#[trigger] passed(h, both, c)) by {
            assert(reaches(h, target, c));
        }
    }
}

dag_fn! {
    /// Every answer, or the proof that there is none.
    fn settle[<H: RetainedHistory>](
        _history: &H, _target: u64, _source: u64, commits: Vec<u64>, visited: usize,
    ) -> (settled: Result<MergeBases, WalkDenial>);
    requires {
        forall|c: u64| #![trigger maximal_common(_history, _target, _source, c)]
            maximal_common(_history, _target, _source, c) <==> commits@.contains(c),
    }
    ensures {
        match settled {
            Ok(bases) => bases.commits@ == commits@ && bases.commits@.len() > 0
                && bases.visited == visited,
            Err(denial) => denial == WalkDenial::EmptyIntersection
                && forall|c: u64| !common(_history, _target, _source, c),
        },
    }
    body {
        if commits.is_empty() {
            verified! {
                assert forall|c: u64| !common(_history, _target, _source, c) by {
                    if common(_history, _target, _source, c) {
                        let maximal = lemma_maximal_exists(_history, _target, _source, c);
                        assert(commits@.contains(maximal));
                    }
                }
            }
            return Err(WalkDenial::EmptyIntersection);
        }
        Ok(MergeBases { commits, visited })
    }
}

dag_loop_fn! {
    /// Every maximal common ancestor of `target` and `source`:
    /// `{ a in Anc(t) ∩ Anc(s) | no b in Anc(t) ∩ Anc(s) with a < b }`.
    ///
    /// Commits are read newest generation first. The walk stops once everything
    /// listed lies below an answer, so history older than the answers is not
    /// read. A commit it needs that is not retained refuses the whole question.
    ///
    /// Complexity: O(commits newer than the oldest answer), at most `budget`.
    pub fn maximal_common_ancestors[<H: RetainedHistory>](
        history: &H, target: u64, source: u64, budget: usize,
    ) -> (walked: Result<MergeBases, WalkDenial>);
    requires { topological(history), }
    ensures {
        match walked {
            Ok(bases) => bases.commits@.len() > 0
                && bases.visited <= budget
                && forall|c: u64| #![trigger maximal_common(history, target, source, c)]
                    maximal_common(history, target, source, c) <==> bases.commits@.contains(c),
            Err(WalkDenial::HistoryUnavailable { missing }) =>
                unavailable(history, target, source, missing),
            Err(WalkDenial::EmptyIntersection) =>
                forall|c: u64| !common(history, target, source, c),
            Err(WalkDenial::WalkBudgetExhausted) => true,
        },
    }
    init {
        let mut frontier = match begin(history, target, source) {
            Ok(frontier) => frontier,
            Err(denial) => return Err(denial),
        };
        let mut commits: Vec<u64> = Vec::new();
        let mut visited: usize = 0;
    }
    while (open(&frontier))
    invariant {
        topological(history),
        visited <= budget,
        walking(history, target, source, frontier@, commits@),
        from_an_end(frontier@),
    }
    decreases { budget - visited }
    step {
        if visited >= budget {
            return Err(WalkDenial::WalkBudgetExhausted);
        }
        visited += 1;
        let before = frontier;
        let found = commits;
        verified! { lemma_newest_is_exact(history, target, source, before@, found@); }
        let mut rest = before;
        let newest = match rest.pop() {
            Some(newest) => newest,
            None => return Err(WalkDenial::EmptyIntersection),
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
        let common = newest.from_target && newest.from_source;
        let mut answered = found;
        if common && !newest.below_common {
            answered.push(newest.commit);
        }
        if common && !open(&rest) {
            verified! {
                assert forall|i: int| #![trigger before@[i]] 0 <= i < before@.len() - 1 implies
                    before@[i].below_common by { assert(rest@[i] == before@[i]); }
                lemma_settled_at_last(
                    history, target, source, before@, found@, answered@);
            }
            return settle(history, target, source, answered, visited);
        }
        frontier = match note_parents(history, rest, newest) {
            Ok(after) => after,
            Err(denial) => {
                verified! {
                    if let WalkDenial::HistoryUnavailable { missing } = denial {
                        lemma_newest_is_reached(
                            history, target, source, before@, found@, missing);
                    }
                }
                return Err(denial);
            }
        };
        commits = answered;
        verified! {
            lemma_step(history, target, source, before@, found@, frontier@, commits@);
        }
    }
    after {
        verified! { lemma_settled(history, target, source, frontier@, commits@); }
        settle(history, target, source, commits, visited)
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    pub proof fn lemma_newest_is_reached<H: RetainedHistory>(
        h: &H, target: u64, source: u64,
        frontier: Seq<FrontierCommit>, found: Seq<u64>, behind: u64,
    )
        requires
            walking(h, target, source, frontier, found),
            from_an_end(frontier),
            frontier.len() > 0,
            reaches(h, frontier.last().commit, behind),
        ensures reaches(h, target, behind) || reaches(h, source, behind),
    {
        lemma_newest_is_exact(h, target, source, frontier, found);
        assert(frontier[frontier.len() - 1] == frontier.last());
        let c = frontier.last().commit;
        if frontier.last().from_target { lemma_reaches_transitive(h, target, c, behind); }
        else { lemma_reaches_transitive(h, source, c, behind); }
    }
}
