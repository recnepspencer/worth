//! Replay seeded topology and binding variants through actual recovery paths.
use super::recovery_fixture::{region_reads, Verdicts};
use super::*;
use serde_json::{json, Value};
use worth_dst::Seed;

#[test]
fn seeded_checkpoint_index_lineage_agrees_across_recovery_paths() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let count = std::env::var("WORTH_DST_SEEDS")
        .ok()
        .map_or(256, |value| value.parse::<u64>().expect("seed count"));
    assert!(count >= 256);
    let trace_dir = std::env::var_os("WORTH_DST_TRACE_DIR");
    for seed in 0..count {
        let (input, verdicts) = run_seed(execution, Seed::new(seed));
        if let Some(dir) = &trace_dir {
            std::fs::create_dir_all(dir).unwrap();
            let mut state = serde_json::to_value(verdicts).unwrap();
            state["input"] = input;
            let trace = json!({
                "#meta": { "format": "ITF" },
                "vars": ["input", "hot", "cold", "carry", "coldRegionReads", "carryRegionReads"],
                "states": [state.clone(), state],
            });
            let file =
                std::path::Path::new(dir).join(format!("checkpoint_index_lineage_{seed}.itf.json"));
            std::fs::write(file, serde_json::to_vec(&trace).unwrap()).unwrap();
        }
    }
}

fn run_seed(execution: &ExecutionRequest<'_, '_>, seed: Seed) -> (Value, Verdicts) {
    let mut rng = seed.rng();
    let mut producer = producer(execution);
    let main = BranchId("main".into());
    let variant = seed.value() % 6;
    let len = 2 + rng.below(3);
    let mut ids = vec![main];
    let mut parents = vec![-1i32];
    if variant == 1 {
        ids.push(fork(execution, &producer, &ids[0], "fork-1"));
        parents.push(0);
    }
    let index = scoped_index(&producer);
    let initial_generation =
        build_at_head(execution, &producer, index, ids.last().unwrap().clone());
    for next in ids.len()..=len {
        ids.push(fork(
            execution,
            &producer,
            &ids[next - 1],
            &format!("fork-{next}"),
        ));
        parents.push((next - 1) as i32);
    }

    let (branch, author, scope, on_chain, retired_names, verdicts) = if variant < 2 {
        let scope = variant as usize;
        let retired = ((scope + 1)..len)
            .filter(|_| rng.below(2) == 0)
            .collect::<Vec<_>>();
        for &branch in &retired {
            let identity = producer.branch_identity(&ids[branch]).unwrap();
            producer.delete_branch(execution, &identity).unwrap();
        }
        if scope == 0 && rng.below(2) == 0 {
            let identity = producer.branch_identity(&ids[len]).unwrap();
            let (_, before) = producer.observe_branch(&identity).unwrap();
            advance(execution, &producer, &ids[len], "gesture");
            let (_, after) = producer.observe_branch(&identity).unwrap();
            producer
                .navigate_branch(execution, &after, &before)
                .unwrap();
        }
        let verdicts =
            assert_binding_survives_reclose(execution, &producer, &ids[len], &initial_generation);
        (len, 0, scope, true, retired, verdicts)
    } else if variant == 5 {
        let retired = len - 1;
        let identity = producer.branch_identity(&ids[retired]).unwrap();
        producer.delete_branch(execution, &identity).unwrap();
        let verdicts = checkpoint_with_unwitnessed_retired_name(execution, &producer);
        parents[retired] = -2;
        (len, 0, 0, true, vec![retired], verdicts)
    } else {
        let (branch, author, scope, on_chain, lawful, foreign) = match variant {
            2 => {
                let sibling = fork(execution, &producer, &ids[0], "sibling");
                parents.push(0);
                advance(execution, &producer, &sibling, "sibling-edit");
                advance(execution, &producer, &ids[len], "selected-edit");
                let foreign = build_at_head(execution, &producer, index, sibling);
                let lawful = build_at_head(execution, &producer, index, ids[len].clone());
                (len, len + 1, len + 1, false, lawful, foreign)
            }
            3 => {
                advance(execution, &producer, &ids[0], "source-edit");
                advance(execution, &producer, &ids[len], "selected-edit");
                let foreign = build_at_head(execution, &producer, index, ids[0].clone());
                let lawful = build_at_head(execution, &producer, index, ids[len].clone());
                (len, 0, 0, false, lawful, foreign)
            }
            _ => {
                let foreign = build_at_head(execution, &producer, index, ids[len].clone());
                (0, 0, len, true, initial_generation, foreign)
            }
        };
        let verdicts = assert_binding_rejected(execution, &producer, &lawful, &foreign);
        (branch, author, scope, on_chain, vec![], verdicts)
    };
    let input = json!({
        "parents": parents,
        "retiredNames": { "#set": retired_names },
        "branch": branch,
        "author": author,
        "scope": scope,
        "sourceOnForkCommitChain": on_chain,
    });
    (input, verdicts)
}

#[test]
fn forged_retired_name_cannot_replace_a_checkpoint_fork_edge() {
    run_seed(&ExecutionRequest::serial(&serial_request()), Seed::new(5));
}

fn checkpoint_with_unwitnessed_retired_name(
    execution: &ExecutionRequest<'_, '_>,
    producer: &RelationalRuntime,
) -> Verdicts {
    let (checkpoint, _) = capture_external_checkpoint(execution, producer);
    let malformed = super::binding_fixture::omit_retired_fork_edges(&checkpoint);
    let hot_source = members_source(&checkpoint);
    // Native decoding catches the missing edge first. Remove the same edge
    // after expansion to exercise the history owner's own fail-closed walk.
    let mut hot_runtime = memory_runtime();
    let hot = hot_runtime
        .durability_recovery()
        .restore_expanded_checkpoint_for_test(execution, &checkpoint, hot_source, true);
    let Err(RelationalRecoveryStop::Durability(hot_denial)) = &hot else {
        panic!("hot checkpoint restore accepted a retired name without its fork edge");
    };
    assert!(
        hot_denial.detail.contains("foreign branch stream"),
        "{hot_denial:?}"
    );
    let cold_source = members_source(&checkpoint);
    let mut cold = memory_runtime();
    let cold_open = cold.durability_recovery().restore_native_checkpoint(
        execution,
        &malformed,
        cold_source.clone(),
    );
    let carry_source = members_source(&checkpoint);
    let mut carry = memory_runtime();
    let carry_open = carry.durability_recovery().restore_native_checkpoint(
        execution,
        &malformed,
        carry_source.clone(),
    );
    for verdict in [&cold_open.as_ref().err(), &carry_open.as_ref().err()] {
        let Some(RelationalRecoveryStop::Durability(denial)) = verdict else {
            panic!("an unproved retired branch must refuse recovery");
        };
        assert!(
            denial.detail.contains("omits retired ancestor edge"),
            "{denial:?}"
        );
    }
    Verdicts {
        hot: hot.is_ok(),
        cold: cold_open.is_ok(),
        carry: carry_open.is_ok(),
        cold_region_reads: region_reads(&cold_source),
        carry_region_reads: region_reads(&carry_source),
    }
}
