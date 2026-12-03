//! The catalog's serving LCA route skips ordinary history on a merged line.

use std::sync::Arc;

use worth_execution::ExecutionRequest;

use super::fixtures::{history_contract, linear_history};
use crate::history::{
    CompositeCommitAncestry, CompositeHistoryCatalog, CompositeRuntimeWorldCommit, MergeParents,
};
use crate::publication::CompositeOwnerExecutionResults;

#[test]
fn a_merge_base_on_the_alternate_parent_skips_long_ordinary_runs() {
    let (mut fixture, mainline) = linear_history(5_001);
    let root = mainline.first().unwrap();
    let before = mainline.last().unwrap();
    let side = fixture.child_of(root);
    let owner = root.identity().owner_identity();
    let merged = merge_of(&mut fixture, before, &side);
    let mut tip = Arc::clone(&merged);
    let mut successors = Vec::new();
    for _ in 0..700 {
        tip = fixture.child_of(&tip);
        successors.push(Arc::clone(&tip));
    }

    let catalog = CompositeHistoryCatalog::new(owner, history_contract(6_000, u64::MAX));
    for commit in mainline.iter().chain([&side, &merged]).chain(&successors) {
        catalog
            .append(Arc::clone(commit), fixture.history_pins(commit))
            .unwrap();
    }
    let request = crate::test_execution_policy::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let answer = catalog
        .maximal_common_ancestors(&execution, tip.identity(), side.identity())
        .unwrap();
    assert_eq!(
        answer
            .commits()
            .map(|commit| commit.identity())
            .collect::<Vec<_>>(),
        [side.identity()]
    );
    assert!(
        answer.visited() <= 4 * tip.generation().ilog2() as usize + 12,
        "walked {}",
        answer.visited()
    );
}

fn merge_of(
    fixture: &mut super::fixtures::HistoryFixture,
    before: &CompositeRuntimeWorldCommit,
    side: &CompositeRuntimeWorldCommit,
) -> Arc<CompositeRuntimeWorldCommit> {
    let owner = before.identity().owner_identity();
    let parents = MergeParents::admit(owner, before.identity(), side.identity(), true).unwrap();
    let ancestry =
        CompositeCommitAncestry::merge(parents, before.generation(), side.generation()).unwrap();
    let issuer = fixture.authority.issuer_mut();
    Arc::new(
        CompositeRuntimeWorldCommit::from_publication(
            issuer.composite_commit().unwrap(),
            ancestry,
            before,
            before.basis().clone(),
            issuer.publication_attempt().unwrap(),
            &CompositeOwnerExecutionResults::retained(),
            None,
        )
        .unwrap(),
    )
}

#[test]
fn maximal_bases_match_all_common_ancestors_across_seeded_merge_histories() {
    let (mut fixture, roots) = linear_history(1);
    let root = &roots[0];
    let request = crate::test_execution_policy::serial_request();
    let execution = ExecutionRequest::serial(&request);
    for seed in 0_u64..256 {
        let mut choice = seed;
        let mut next = || {
            choice = choice.wrapping_mul(6364136223846793005).wrapping_add(1);
            (choice >> 32) as usize
        };
        let catalog = CompositeHistoryCatalog::new(
            root.identity().owner_identity(),
            history_contract(20, u64::MAX),
        );
        catalog
            .append(Arc::clone(root), fixture.history_pins(root))
            .unwrap();
        let mut graph = vec![Arc::clone(root)];
        let mut ancestors = vec![1_u32];
        let mut trace = Trace::new();
        for ordinal in 1..20 {
            let parent = next() % ordinal;
            let alternate = (next() % 2 != 0)
                .then(|| next() % ordinal)
                .filter(|alternate| *alternate != parent);
            let commit = match alternate {
                Some(other) => merge_of(&mut fixture, &graph[parent], &graph[other]),
                None => fixture.child_of(&graph[parent]),
            };
            let mut reachable = ancestors[parent] | (1 << ordinal);
            if let Some(other) = alternate {
                reachable |= ancestors[other];
            }
            ancestors.push(reachable);
            catalog
                .append(Arc::clone(&commit), fixture.history_pins(&commit))
                .unwrap();
            graph.push(commit);
            trace.append(parent, alternate);
        }

        for left in 0..graph.len() {
            for right in 0..left {
                let common = ancestors[left] & ancestors[right];
                let older = (0..graph.len())
                    .filter(|&node| common & (1 << node) != 0)
                    .fold(0_u32, |older, node| {
                        older | (ancestors[node] & !(1 << node))
                    });
                let expected = common & !older;
                let found = catalog
                    .maximal_common_ancestors(
                        &execution,
                        graph[left].identity(),
                        graph[right].identity(),
                    )
                    .unwrap();
                let actual: Vec<_> = found
                    .commits()
                    .map(|base| {
                        graph
                            .iter()
                            .position(|row| row.identity() == base.identity())
                            .unwrap()
                    })
                    .collect();
                assert_eq!(
                    actual.iter().fold(0_u32, |mask, row| mask | (1 << row)),
                    expected,
                    "seed {seed}, pair {left}/{right}",
                );
                assert_eq!(actual.len(), expected.count_ones() as usize);
                if right + 1 == left || right == 0 {
                    trace.query(left, right, &actual);
                }
            }
        }
        trace.write(seed);
    }
}

struct Trace {
    output: Option<(std::path::PathBuf, Vec<serde_json::Value>)>,
}

impl Trace {
    fn new() -> Self {
        Self {
            output: std::env::var_os("WORTH_DST_TRACE_DIR")
                .map(|dir| (dir.into(), vec![Self::row("init", 0, -1, 0, 0, &[])])),
        }
    }

    fn append(&mut self, parent: usize, alternate: Option<usize>) {
        if let Some((_, rows)) = &mut self.output {
            rows.push(Self::row(
                "append",
                parent,
                alternate.map_or(-1, |row| row as i64),
                0,
                0,
                &[],
            ));
        }
    }

    fn query(&mut self, left: usize, right: usize, bases: &[usize]) {
        if let Some((_, rows)) = &mut self.output {
            rows.push(Self::row("query", 0, -1, left, right, bases));
        }
    }

    fn write(self, seed: u64) {
        if let Some((dir, states)) = self.output {
            let trace = serde_json::json!({
                "#meta": { "format": "ITF" },
                "vars": ["kind", "parent", "alternate", "left", "right", "bases"],
                "states": states,
            });
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join(format!("merged_ancestry_{seed}.itf.json")),
                trace.to_string(),
            )
            .unwrap();
        }
    }

    fn row(
        kind: &str,
        parent: usize,
        alternate: i64,
        left: usize,
        right: usize,
        bases: &[usize],
    ) -> serde_json::Value {
        serde_json::json!({
            "kind": kind,
            "parent": parent,
            "alternate": alternate,
            "left": left,
            "right": right,
            "bases": { "#set": bases },
        })
    }
}
