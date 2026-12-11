//! Random commit DAGs with up to three live branches merging into each
//! other (so criss-crosses arise), each commit carrying a small keyed
//! state. Merge-base discovery, exclusive-commit walks and the fast-forward
//! rule are compared with a brute-force search of the whole
//! history, and every merge commit reconciles its state against all of its
//! merge bases, in both directions.

use std::collections::{BTreeMap, BTreeSet};

use dst_court::{Rng, Trace};
use worth_merge::{
    check_all_bases_agree, exclusive_commits, maximal_common_ancestors, merge_advance,
    reconcile_field, successor_generation, Error, FieldOutcome, FieldSides, MergeAdvance,
    MergePolicy, RetainedCommit, RetainedHistory,
};

use super::image;

type State = BTreeMap<u8, Vec<u8>>;
const KEYS: u8 = 6;

#[derive(Default)]
struct History {
    commits: BTreeMap<u64, RetainedCommit>,
    states: BTreeMap<u64, State>,
}

impl RetainedHistory for History {
    fn read(&self, commit: u64) -> Option<RetainedCommit> {
        self.commits.get(&commit).copied()
    }
}

impl History {
    fn add(&mut self, mainline: Option<u64>, source: Option<u64>, state: State) -> u64 {
        let id = self.commits.len() as u64 + 1;
        let generation = match mainline {
            None => 0,
            Some(m) => successor_generation(
                self.commits[&m].generation,
                source.map(|s| self.commits[&s].generation),
            )
            .expect("small generations"),
        };
        self.commits.insert(
            id,
            RetainedCommit {
                generation,
                mainline,
                source,
            },
        );
        self.states.insert(id, state);
        id
    }

    /// The commit and everything it descends from.
    fn ancestry(&self, commit: u64) -> BTreeSet<u64> {
        let mut seen = BTreeSet::new();
        let mut pending = vec![commit];
        while let Some(c) = pending.pop() {
            if seen.insert(c) {
                let parents = self.commits[&c];
                pending.extend(parents.mainline.into_iter().chain(parents.source));
            }
        }
        seen
    }

    /// Common ancestors that are no other common ancestor's ancestor.
    fn maximal(&self, a: u64, b: u64) -> BTreeSet<u64> {
        let common: BTreeSet<u64> = self
            .ancestry(a)
            .intersection(&self.ancestry(b))
            .copied()
            .collect();
        common
            .iter()
            .copied()
            .filter(|c| {
                !common
                    .iter()
                    .any(|d| d != c && self.ancestry(*d).contains(c))
            })
            .collect()
    }

    /// Reconciles `target`'s and `source`'s states against every merge
    /// base; bases that disagree on a key make it a conflict.
    fn merged(&self, target: u64, source: u64, bases: &[u64]) -> (State, Vec<u8>) {
        let mut state = State::new();
        let mut conflicts = Vec::new();
        for key in 0..KEYS {
            let side = |c: u64| self.states[&c].get(&key).cloned();
            let outcomes: Vec<FieldOutcome> = bases
                .iter()
                .map(|base| {
                    let sides = FieldSides {
                        base: side(*base),
                        target: side(target),
                        source: side(source),
                        ..FieldSides::default()
                    };
                    reconcile_field(MergePolicy::FailOnConflict, &sides)
                })
                .collect();
            let resolved = match &outcomes[0] {
                _ if !check_all_bases_agree(&outcomes) => None,
                FieldOutcome::Target => Some(side(target)),
                FieldOutcome::Source => Some(side(source)),
                FieldOutcome::BothModified => None,
                other => panic!("a plain value resolved to {other:?}"),
            };
            match resolved {
                Some(Some(value)) => drop(state.insert(key, value)),
                Some(None) => {}
                // A conflict is resolved for the target, as a user would.
                None => {
                    conflicts.push(key);
                    if let Some(value) = side(target) {
                        state.insert(key, value);
                    }
                }
            }
        }
        (state, conflicts)
    }
}

pub fn walk(rng: &mut Rng, step: usize, trace: &mut Trace) {
    let mut history = History::default();
    let root_state: State = (0..KEYS)
        .filter_map(|k| image(rng).map(|v| (k, v)))
        .collect();
    let root = history.add(None, None, root_state);
    let mut heads = [root; 3];
    let size = rng.range(4, 28);
    trace.op(step, format_args!("history walk over {size} commits"));
    while (history.commits.len() as u64) < size {
        let lane = rng.index(heads.len());
        let other = rng.index(heads.len());
        if other != lane && heads[other] != heads[lane] && rng.chance(2, 5) {
            let (target, source) = (heads[lane], heads[other]);
            let bases = maximal(&history, target, source);
            let (state, conflicts) = history.merged(target, source, &bases);
            let (mirror_state, mirror_conflicts) = history.merged(source, target, &bases);
            assert_eq!(
                conflicts, mirror_conflicts,
                "merge {target}<-{source}: the conflict set is direction-free"
            );
            for key in (0..KEYS).filter(|k| !conflicts.contains(k)) {
                assert_eq!(
                    state.get(&key),
                    mirror_state.get(&key),
                    "merge {target}<-{source}: key {key} agrees both ways"
                );
            }
            trace.note(format_args!(
                "merge {target}<-{source} bases={bases:?} conflicts={conflicts:?}"
            ));
            heads[lane] = history.add(Some(target), Some(source), state);
        } else {
            let mut state = history.states[&heads[lane]].clone();
            let key = rng.below(u64::from(KEYS)) as u8;
            match image(rng) {
                Some(value) => state.insert(key, value),
                None => state.remove(&key),
            };
            heads[lane] = history.add(Some(heads[lane]), None, state);
        }
    }
    probe_walks(&history, rng);
}

/// Merge bases from the crate, checked against brute force and for symmetry.
fn maximal(history: &History, a: u64, b: u64) -> Vec<u64> {
    let found = maximal_common_ancestors(history, a, b, usize::MAX)
        .expect("an unbounded walk over a rooted history");
    let set: BTreeSet<u64> = found.commits.iter().copied().collect();
    assert_eq!(
        set.len(),
        found.commits.len(),
        "each merge base is listed once"
    );
    assert_eq!(set, history.maximal(a, b), "merge bases of {a} and {b}");
    let mirrored = maximal_common_ancestors(history, b, a, usize::MAX).expect("unbounded");
    assert_eq!(
        mirrored.commits.iter().copied().collect::<BTreeSet<_>>(),
        set,
        "merge bases are symmetric"
    );
    found.commits
}

fn probe_walks(history: &History, rng: &mut Rng) {
    let len = history.commits.len() as u64;
    for _ in 0..4 {
        let (a, b) = (rng.range(1, len), rng.range(1, len));
        maximal(history, a, b);
        let budget = rng.range(1, len + 2) as usize;
        match maximal_common_ancestors(history, a, b, budget) {
            Ok(bases) => {
                assert!(bases.visited <= budget, "a bounded walk stays in budget");
                assert_eq!(
                    bases.commits.iter().copied().collect::<BTreeSet<_>>(),
                    history.maximal(a, b),
                    "bounded merge bases"
                );
            }
            Err(error) => assert_eq!(
                error,
                Error::WalkBudgetExhausted,
                "a short budget refuses, never misanswers"
            ),
        }
        let exclusive = exclusive_commits(history, a, b, usize::MAX).expect("unbounded");
        let want: BTreeSet<u64> = history
            .ancestry(a)
            .difference(&history.ancestry(b))
            .copied()
            .collect();
        assert_eq!(
            exclusive.commits.iter().copied().collect::<BTreeSet<_>>(),
            want,
            "commits in {a} but not {b}"
        );
        // Merging `b` into `a` is up to date when `a` reaches `b`, and a
        // fast-forward when `b` reaches `a`, through either parent.
        let (behind, ahead) = (
            history.ancestry(a).contains(&b),
            history.ancestry(b).contains(&a),
        );
        let want = if behind {
            MergeAdvance::UpToDate
        } else if ahead {
            MergeAdvance::FastForward
        } else {
            MergeAdvance::Diverged
        };
        match maximal_common_ancestors(history, a, b, usize::MAX) {
            Ok(bases) => assert_eq!(
                merge_advance(history, &bases, a, b),
                want,
                "merging {b} into {a}"
            ),
            Err(error) => {
                assert_eq!(error, Error::EmptyIntersection, "unbounded");
                assert_eq!(want, MergeAdvance::Diverged, "unrelated commits diverge");
            }
        }
    }
}
