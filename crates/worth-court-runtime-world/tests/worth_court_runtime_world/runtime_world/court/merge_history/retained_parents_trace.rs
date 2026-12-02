//! What history compaction keeps of a branch that was merged and then ended,
//! and of one that was not, written for the Lean conformance executable
//! (`proofs/lean/semantic_git`, `NoDanglingParent`) to
//! `<WORTH_SEMANTIC_GIT_TRACE_DIR>/retained_parents.ndjson`.
use std::fmt::Write as _;

use super::{close, fork, merge, publish, Court};
use worth_execution::ExecutionRequest;
use worth_runtime_world::facade::*;

#[test]
fn compaction_keeps_exactly_the_merged_heads_of_ended_branches() {
    let mut trace = String::new();
    for merged in [false, true] {
        for length in 1..=3 {
            let funding = crate::test_execution_policy::serial_request();
            let request = ExecutionRequest::serial(&funding);
            let court = Court::compile();
            let root = court.bootstrap();
            let mut side = fork(&court, &request, &root, "side");
            let mut commits = Vec::new();
            for amount in 0..length {
                side = publish(&court, &side, &(7 + amount).to_string());
                commits.push(side.selected_commit().clone());
            }
            let mut head = publish(&court, &root, "5");
            if merged {
                head = merge(&court, &head, &side, "9");
            }
            let recovery = court.world.recovery_port();
            let source = side.selected_commit().clone();
            drop(
                court
                    .world
                    .branch_port()
                    .retire_product_branch_with_request(&side, &request)
                    .unwrap(),
            );
            drop(side);
            recovery
                .release_retired_branch_history_with_request(&source, &request)
                .unwrap();
            for amount in ["10", "11"] {
                head = publish(&court, &head, amount);
            }
            drop(
                recovery
                    .retire_changed_history_with_request(&request)
                    .unwrap(),
            );
            drop(
                recovery
                    .retire_unprotected_history_with_request(head.selected_commit(), &request)
                    .unwrap(),
            );
            let retained = recovery.retained_commits(&commits).unwrap();
            let ordinals = |commits: &[CompositeCommitIdentity]| {
                commits
                    .iter()
                    .map(|commit| commit.ordinal().to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            };
            writeln!(
                trace,
                r#"{{"merged":{merged},"fork":[{}],"retained":[{}]}}"#,
                ordinals(&commits),
                ordinals(&retained)
            )
            .unwrap();
            assert_eq!(merged, retained.contains(&source));
            close(&court, &request, &[]);
            drop((root, head));
            court.finish();
        }
    }
    if let Some(dir) = std::env::var_os("WORTH_SEMANTIC_GIT_TRACE_DIR") {
        std::fs::write(
            std::path::Path::new(&dir).join("retained_parents.ndjson"),
            trace,
        )
        .unwrap();
    }
}
