//! `forks_inheriting` over the real cutoff-indexed `children_by_cutoff` as a
//! conformance trace for the proved Lean model
//! (`proofs/lean/persistent_naming`, `ForkChildrenCost`).
//!
//! Forks are recorded with `record_fork_ancestry_metadata`, re-forks that
//! move a branch to another source included; a commit then asks which forks
//! inherit it. Each line records the reverse index as Rust keeps it, the
//! committing branches, the commit and the forks `forks_inheriting` returned.
//! With `WORTH_PERSISTENT_NAMING_TRACE_DIR=<dir>` the lines are written to
//! `<dir>/fork_children.ndjson`, which `lake exe conformance` checks.
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Arc;

use crate::contracts::history::data::coordinates::{BranchId, CommitId};

use crate::lineage::naming_pages::{store::ColdNamingStore, tests::MemSource};
use crate::lineage::tiered::{ColdNamingSource, PinnedNamingStore};
use worth_relational_storage::internal_port::storage::residency::chunked::cold_member_port::CollectedMembers;

use super::super::LineageSubsystem;
use super::{ForkAncestry, LineageState};

fn branch(n: u64) -> BranchId {
    BranchId(n.to_string())
}

fn number(branch: &BranchId) -> u64 {
    branch.0.parse().unwrap()
}

/// One commit's line over forks recorded as `(target, source, cutoff)`, and
/// the forks Rust found.
fn trace_commit(forks: &[(u64, u64, u64)], seeds: &[u64], commit: u64) -> (String, Vec<u64>) {
    let mut state = LineageState::empty();
    for &(target, source, cutoff) in forks {
        state.record_fork_ancestry_metadata(branch(target), branch(source), CommitId(cutoff));
    }
    let found = assert_matches_ancestry(&state.fork_ancestry, forks, seeds, commit);
    let rows: Vec<String> = state
        .fork_ancestry
        .children_by_cutoff
        .iter()
        .map(|(parent, by_cutoff)| {
            let cutoffs: Vec<String> = by_cutoff
                .iter()
                .map(|(cutoff, children)| {
                    let children: Vec<u64> = children.iter().map(number).collect();
                    format!("[{},{children:?}]", cutoff.0)
                })
                .collect();
            format!("[{},[{}]]", number(parent), cutoffs.join(","))
        })
        .collect();
    let line = format!(
        r#"{{"kind":"fork_children","forks":[{}],"seeds":{seeds:?},"commit":{commit},"top":{},"found":{found:?}}}"#,
        rows.join(","),
        u64::MAX
    );
    (line, found)
}

/// Walk the fixture's own forward origins from every target. Re-forking
/// replaces a target's prior origin. A path stops once it falls below the commit.
fn assert_matches_ancestry(
    indexed: &ForkAncestry,
    forks: &[(u64, u64, u64)],
    seeds: &[u64],
    commit: u64,
) -> Vec<u64> {
    let parents: BTreeMap<_, _> = forks
        .iter()
        .map(|&(child, parent, cutoff)| (child, (parent, cutoff)))
        .collect();
    let expected: Vec<_> = parents
        .keys()
        .copied()
        .filter(|&child| {
            let mut cursor = child;
            while let Some(&(parent, cutoff)) = parents.get(&cursor) {
                if cutoff < commit {
                    return false;
                }
                if seeds.contains(&parent) {
                    return true;
                }
                cursor = parent;
            }
            false
        })
        .collect();
    let seeds: Vec<_> = seeds.iter().copied().map(branch).collect();
    let mut found: Vec<_> = indexed
        .forks_inheriting(seeds.iter(), CommitId(commit))
        .iter()
        .map(number)
        .collect();
    found.sort_unstable();
    assert_eq!(found, expected, "seeds {seeds:?} at {commit}");
    found
}

/// Branch `0` commits at `100` over `older` forks taken before it, forks that
/// inherit it (`1` at the commit, `2` after it, `3` off `1`, `5` off `3`), and
/// forks that do not (`4` off `2` before the commit, `6` off `2` earlier).
fn inheriting_tree(older: u64) -> Vec<(u64, u64, u64)> {
    let mut forks: Vec<_> = (0..older).map(|i| (1000 + i, 0, 1 + i % 99)).collect();
    forks.extend([
        (1, 0, 100),
        (2, 0, 150),
        (3, 1, 120),
        (4, 2, 90),
        (5, 3, 130),
        (6, 2, 50),
    ]);
    forks
}

#[test]
fn forks_inheriting_finds_exactly_the_forks_reaching_the_commit_against_the_proved_model() {
    let mut trace = String::new();
    let mut found_over_older = Vec::new();
    for older in [0, 8, 64, 512] {
        let (line, found) = trace_commit(&inheriting_tree(older), &[0], 100);
        found_over_older.push(found);
        let _ = writeln!(trace, "{line}");
    }
    let mut moved = inheriting_tree(8);
    // `7` is re-forked from `4`, emptying `0`'s row at `110`; `8` from `5`.
    moved.extend([(7, 0, 110), (7, 4, 140), (8, 5, 100), (8, 1, 99)]);
    let cases: [(&[(u64, u64, u64)], &[u64], u64); 6] = [
        (&moved, &[0], 100),
        (&moved, &[4, 0], 100),
        (&moved, &[1, 0], 99),
        (&moved, &[2], 151),
        (&moved, &[9], 100),
        (&[], &[0], 100),
    ];
    for (forks, seeds, commit) in cases {
        let _ = writeln!(trace, "{}", trace_commit(forks, seeds, commit).0);
    }
    if let Ok(dir) = std::env::var("WORTH_PERSISTENT_NAMING_TRACE_DIR") {
        std::fs::write(format!("{dir}/fork_children.ndjson"), trace).unwrap();
    }
    for found in found_over_older {
        assert_eq!(found, [1, 2, 3, 5], "older forks never change the result");
    }
}

#[derive(Debug)]
struct CheckpointSource(Arc<ColdNamingStore>);

impl ColdNamingSource for CheckpointSource {
    fn store(&self) -> Option<PinnedNamingStore> {
        Some(PinnedNamingStore::unpinned(self.0.clone()))
    }
}

#[test]
fn cold_reopen_indexes_inherited_commits_through_compacted_branch_custody() {
    let live = LineageSubsystem::new();
    let retired_edges = [(1, 0, 100), (2, 1, 120)];
    let live_edges = [(3, 2, 130), (4, 2, 90), (5, 0, 110)];
    let mut before_compaction: Vec<_> = retired_edges.into_iter().chain(live_edges).collect();
    before_compaction.push((6, 0, 115)); // A retired leaf without surviving descendants.
    for &(child, parent, commit) in &before_compaction {
        live.naming_basis_binding().register_fork_ancestry(
            branch(child),
            branch(parent),
            CommitId(commit),
        );
    }
    // Sealing only the surviving roster compacts the two intermediate branches
    // to retired fork edges. Restore live-cell origins before the naming root.
    let roster = [0, 3, 4, 5].map(branch);
    let mut sink = CollectedMembers::default();
    let manifest = Arc::new(live.freeze_naming().seal(&roster, &mut sink).unwrap());
    assert_eq!(
        manifest
            .retired_forks
            .iter()
            .map(|edge| number(&edge.branch))
            .collect::<Vec<_>>(),
        [1, 2]
    );
    manifest.validate().unwrap();
    let store = Arc::new(ColdNamingStore::open(
        manifest.clone(),
        MemSource::from_sink(sink),
    ));
    let reopened = LineageSubsystem::new();
    for (child, parent, commit) in live_edges {
        reopened.record_fork_ancestry_metadata(branch(child), branch(parent), CommitId(commit));
    }
    reopened.install_cold_naming(Arc::new(CheckpointSource(store)), &manifest);

    let forks: Vec<_> = retired_edges.into_iter().chain(live_edges).collect();
    let live = live.state.read();
    let reopened = reopened.state.read();
    for seeds in [&[0][..], &[2], &[0, 2], &[4]] {
        for commit in [89, 90, 100, 101, 110, 120, 131] {
            assert_matches_ancestry(&live.fork_ancestry, &before_compaction, seeds, commit);
            assert_matches_ancestry(&reopened.fork_ancestry, &forks, seeds, commit);
        }
    }
}

#[test]
fn refork_replaces_its_cutoff_and_parent_only_in_the_detached_runtime() {
    let original = [(1, 0, 80), (2, 0, 80), (3, 1, 100), (4, 2, 110)];
    let replaced = [(3, 2, 90), (3, 2, 90), (4, 2, 75)];
    let mut state = LineageState::empty();
    for (child, parent, cutoff) in original {
        state.record_fork_ancestry_metadata(branch(child), branch(parent), CommitId(cutoff));
    }
    let mut detached = state.fork_detached();
    for (child, parent, cutoff) in replaced {
        detached.record_fork_ancestry_metadata(branch(child), branch(parent), CommitId(cutoff));
    }
    let updated: Vec<_> = original.into_iter().chain(replaced).collect();
    for seeds in [&[0][..], &[1], &[2], &[0, 2, 2], &[1, 2]] {
        for commit in [75, 76, 80, 81, 90, 91, 110, 111] {
            assert_matches_ancestry(&state.fork_ancestry, &original, seeds, commit);
            assert_matches_ancestry(&detached.fork_ancestry, &updated, seeds, commit);
        }
    }
}
