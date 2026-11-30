//! The verified walks over arbitrary histories, against a set oracle, as a
//! conformance trace for the proved Lean model (`MergeBaseExact`,
//! `ParentOrderCanonical`).
//!
//! Each line is one history as `[commit, generation, mainline, source]` rows,
//! the commits a caller no longer retains, and every question with Rust's
//! answer. With `WORTH_SEMANTIC_GIT_TRACE_DIR=<dir>` the lines are written to
//! `<dir>/merge_base.ndjson`, which `lake exe conformance` checks.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use worth_runtime_world::facade::commit_dag::*;
use worth_runtime_world::facade::MergeParentsDenial;

const WIDE: usize = 1_000;

#[derive(Default)]
struct History {
    commits: BTreeMap<u64, RetainedCommit>,
    missing: BTreeSet<u64>,
}

impl RetainedHistory for History {
    fn read(&self, commit: u64) -> Option<RetainedCommit> {
        (!self.missing.contains(&commit)).then(|| self.commits.get(&commit).copied())?
    }
}

impl History {
    fn commit(&mut self, mainline: Option<u64>, source: Option<u64>) -> u64 {
        let commit = self.commits.len() as u64 + 1;
        let generation = match mainline {
            None => 0,
            Some(mainline) => successor_generation(
                self.commits[&mainline].generation,
                source.map(|source| self.commits[&source].generation),
            )
            .unwrap(),
        };
        self.commits.insert(
            commit,
            RetainedCommit {
                generation,
                mainline,
                source,
            },
        );
        commit
    }

    /// A commit and its ancestors, by exhaustive search over the whole history.
    fn ancestors(&self, commit: u64) -> BTreeSet<u64> {
        let mut found = BTreeSet::from([commit]);
        let mut open = vec![commit];
        while let Some(next) = open.pop() {
            let read = self.commits[&next];
            for parent in read.mainline.into_iter().chain(read.source) {
                if found.insert(parent) {
                    open.push(parent);
                }
            }
        }
        found
    }

    fn maximal(&self, target: u64, source: u64) -> BTreeSet<u64> {
        let common: BTreeSet<_> = self
            .ancestors(target)
            .intersection(&self.ancestors(source))
            .copied()
            .collect();
        common
            .iter()
            .filter(|commit| {
                !common
                    .iter()
                    .any(|above| above != *commit && self.ancestors(*above).contains(commit))
            })
            .copied()
            .collect()
    }

    fn mainline(&self, commit: u64) -> Vec<u64> {
        let mut chain = vec![commit];
        while let Some(parent) = self.commits[chain.last().unwrap()].mainline {
            chain.push(parent);
        }
        chain
    }
}

#[test]
fn unrelated_histories_have_no_common_ancestor() {
    let mut history = History::default();
    let (left, right) = (history.commit(None, None), history.commit(None, None));
    let left = history.commit(Some(left), None);
    assert_eq!(
        maximal_common_ancestors(&history, left, right, WIDE),
        Err(WalkDenial::EmptyIntersection)
    );
    assert_eq!(
        FirstParentFastForward::check(&history, left, right, WIDE)
            .unwrap()
            .relation,
        FirstParentRelation::NotFirstParent
    );
}

/// S4: a question whose answer depends on a missing commit refuses, and names it.
#[test]
fn a_missing_commit_refuses_only_the_questions_that_need_it() {
    let mut history = History::default();
    let root = history.commit(None, None);
    let base = history.commit(Some(root), None);
    let left = history.commit(Some(base), None);
    let right = history.commit(Some(base), None);
    let above = history.commit(Some(left), None);
    history.missing.insert(base);
    for (target, source) in [(left, right), (above, right), (base, left), (left, base)] {
        assert_eq!(
            maximal_common_ancestors(&history, target, source, WIDE),
            Err(WalkDenial::HistoryUnavailable { missing: base })
        );
    }
    assert_eq!(
        maximal_common_ancestors(&history, above, left, WIDE)
            .unwrap()
            .commits,
        [left],
        "nothing behind the answer is needed"
    );
    assert_eq!(
        FirstParentFastForward::check(&history, root, above, WIDE),
        Err(WalkDenial::HistoryUnavailable { missing: base })
    );
}

#[test]
fn a_merge_names_two_owned_retained_commits_in_order() {
    let claim = MergeClaim {
        selected: 4,
        mainline: 4,
        source: 9,
        same_owner: true,
        source_retained: true,
    };
    let admitted = admit_merge(claim).unwrap();
    assert_eq!((admitted.mainline(), admitted.source()), (4, 9));
    for (claim, denial) in [
        (
            MergeClaim {
                same_owner: false,
                ..claim
            },
            MergeParentsDenial::ForeignOwner,
        ),
        (
            MergeClaim {
                selected: 5,
                ..claim
            },
            MergeParentsDenial::MainlineMoved,
        ),
        (
            MergeClaim { source: 4, ..claim },
            MergeParentsDenial::SameCommit,
        ),
        (
            MergeClaim {
                source_retained: false,
                ..claim
            },
            MergeParentsDenial::SourceUnavailable,
        ),
    ] {
        assert_eq!(admit_merge(claim), Err(denial));
    }
    assert_eq!(successor_generation(3, Some(7)), Some(8));
    assert_eq!(successor_generation(7, Some(3)), Some(8));
    assert_eq!(successor_generation(7, None), Some(8));
    assert_eq!(successor_generation(0, Some(u64::MAX)), None);
}

struct Seed(u64);

impl Seed {
    fn below(&mut self, count: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % count
    }
}

fn seeded(seed: &mut Seed) -> History {
    let mut history = History::default();
    for _ in 0..1 + seed.below(14) {
        let count = history.commits.len() as u64;
        if count == 0 || seed.below(8) == 0 {
            history.commit(None, None);
            continue;
        }
        let mainline = 1 + seed.below(count);
        let source = 1 + seed.below(count);
        let merges = source != mainline && seed.below(2) == 0;
        history.commit(Some(mainline), merges.then_some(source));
    }
    for commit in 1..=history.commits.len() as u64 {
        if seed.below(12) == 0 {
            history.missing.insert(commit);
        }
    }
    history
}

/// Rust's answer, checked against the oracle, as the trace spells it.
fn answered(history: &History, target: u64, source: u64, budget: usize) -> String {
    let maximal = history.maximal(target, source);
    match maximal_common_ancestors(history, target, source, budget) {
        Ok(bases) => {
            assert!(bases.visited <= budget);
            assert_eq!(
                bases.commits.iter().copied().collect::<BTreeSet<_>>(),
                maximal
            );
            assert_eq!(bases.commits.len(), maximal.len(), "each is listed once");
            let mut sorted = bases.commits;
            sorted.sort_unstable();
            format!("[\"bases\",{sorted:?}]")
        }
        Err(WalkDenial::HistoryUnavailable { missing }) => {
            assert!(history.missing.contains(&missing));
            let both = history.ancestors(target);
            assert!(both
                .union(&history.ancestors(source))
                .any(|one| *one == missing));
            format!("[\"history_unavailable\",[{missing}]]")
        }
        Err(WalkDenial::EmptyIntersection) => {
            assert!(maximal.is_empty());
            "[\"empty_intersection\",[]]".to_owned()
        }
        Err(WalkDenial::WalkBudgetExhausted) => {
            assert!(budget < history.commits.len() + 1, "a wide budget suffices");
            "[\"walk_budget_exhausted\",[]]".to_owned()
        }
    }
}

/// The commits only `head` reaches, against the same search.
fn check_exclusive(history: &History, head: u64, below: u64) {
    let expected: BTreeSet<_> = &history.ancestors(head) - &history.ancestors(below);
    match exclusive_commits(history, head, below, WIDE) {
        Ok(range) => {
            let newest_first = range.commits.windows(2).all(|pair| {
                let [newer, older] = pair else { return true };
                history.commits[older].generation <= history.commits[newer].generation
            });
            assert!(newest_first, "{range:?}");
            let listed: BTreeSet<_> = range.commits.iter().copied().collect();
            assert_eq!(listed.len(), range.commits.len(), "each is listed once");
            assert_eq!(listed, expected);
        }
        Err(WalkDenial::HistoryUnavailable { missing }) => {
            assert!(history.missing.contains(&missing));
        }
        Err(other) => panic!("a wide exclusive walk: {other:?}"),
    }
}

fn forwarded(history: &History, target: u64, source: u64) -> &'static str {
    let on_mainline = history.mainline(source).contains(&target);
    match FirstParentFastForward::check(history, target, source, WIDE) {
        Ok(checked) => match checked.relation {
            FirstParentRelation::Same => {
                assert_eq!(target, source);
                "same"
            }
            FirstParentRelation::FastForward => {
                assert!(on_mainline && target != source);
                "fast_forward"
            }
            FirstParentRelation::NotFirstParent => {
                assert!(!on_mainline);
                "not_first_parent"
            }
        },
        Err(WalkDenial::HistoryUnavailable { missing }) => {
            assert!(history.missing.contains(&missing));
            "forward_unavailable"
        }
        Err(other) => panic!("a wide first-parent walk: {other:?}"),
    }
}

#[test]
fn seeded_walks_match_a_search_of_the_whole_history() {
    let mut seed = Seed(0x9e37_79b9);
    let mut trace = String::new();
    let mut dispositions = BTreeSet::new();
    let mut widest = 0;
    for _ in 0..160 {
        let history = seeded(&mut seed);
        let count = history.commits.len() as u64;
        let mut asked = String::new();
        for target in 1..=count {
            for source in 1..=count {
                let budget = if seed.below(6) == 0 {
                    seed.below(4) as usize
                } else {
                    WIDE
                };
                let answer = answered(&history, target, source, budget);
                dispositions.insert(answer.split(',').next().unwrap().to_owned());
                widest = widest.max(history.maximal(target, source).len());
                check_exclusive(&history, target, source);
                let forward = forwarded(&history, target, source);
                dispositions.insert(forward.to_owned());
                let comma = if asked.is_empty() { "" } else { "," };
                write!(
                    asked,
                    "{comma}[{target},{source},{budget},{answer},\"{forward}\"]"
                )
                .unwrap();
            }
        }
        let rows: Vec<_> = history
            .commits
            .iter()
            .map(|(commit, read)| {
                let named =
                    |parent: Option<u64>| parent.map_or("null".to_owned(), |p| p.to_string());
                format!(
                    "[{commit},{},{},{}]",
                    read.generation,
                    named(read.mainline),
                    named(read.source)
                )
            })
            .collect();
        writeln!(
            trace,
            r#"{{"commits":[{}],"missing":{:?},"asked":[{asked}]}}"#,
            rows.join(","),
            history.missing.iter().collect::<Vec<_>>()
        )
        .unwrap();
    }
    assert_eq!(
        dispositions.len(),
        8,
        "every answer is exercised: {dispositions:?}"
    );
    assert!(widest > 1, "including a criss-cross");
    if let Ok(dir) = std::env::var("WORTH_SEMANTIC_GIT_TRACE_DIR") {
        std::fs::write(format!("{dir}/merge_base.ndjson"), trace).unwrap();
    }
}
