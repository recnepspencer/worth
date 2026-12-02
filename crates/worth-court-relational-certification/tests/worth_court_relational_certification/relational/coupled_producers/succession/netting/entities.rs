//! C-1: a successor round's creates against its chain's (#119 N2, N3, M-ID).
use super::*;

/// Rounds of the owned Birth route, each `(keys, value)`, optionally with
/// an authored stage writing the carrier after the head.
fn rounds(stage: bool, rounds: &[(&[&str], &str)]) -> Run {
    let ids = RefCell::new(Vec::new());
    let run = run(stage, &|world, execution, candidate| {
        let (keys, value) = rounds[0];
        birth_round(world, execution, candidate, keys, value)?;
        let meaning = world.meaning("owned");
        *ids.borrow_mut() = candidate
            .appended_output_entities(execution, "owned", &meaning)?
            .expect("the appended route")
            .to_vec();
        if stage {
            candidate.append_authored_stage(
                execution,
                world.carrier,
                &none(),
                vec![update(world.carrier, "stage-carrier")],
            )?;
        }
        for (keys, value) in &rounds[1..] {
            birth_round(world, execution, candidate, keys, value)?;
        }
        Ok(())
    })
    .unwrap();
    let head = ids.into_inner();
    assert!(!head.is_empty());
    run
}

#[test]
fn kept_dropped_and_new_keys_commit_the_one_round_answer() {
    for stage in [false, true] {
        let chain = rounds(stage, &[(&["a", "b"], "1"), (&["a", "c"], "2")]);
        let one = rounds(stage, &[(&["a", "c"], "2")]);
        assert_eq!(
            chain.observed, one.observed,
            "the same images, stage={stage}"
        );
        assert_eq!(
            chain.outputs.keys().collect::<Vec<_>>(),
            vec!["a", "c"],
            "b is never published"
        );
        // N3/M-ID: the kept key keeps the identity its head allocated.
        let head = rounds(stage, &[(&["a", "b"], "1")]);
        assert_eq!(
            chain.outputs["a"], head.outputs["a"],
            "a keeps its identity"
        );
        assert_ne!(
            chain.outputs["c"], head.outputs["b"],
            "c never reuses b's slot"
        );
    }
}

#[test]
fn a_successor_round_replays_its_plan_allocations_like_the_one_round_answer() {
    // Every plan and ownership-completion allocation replays with history
    // parity, for the chain and for its one-round answer.
    for rounds_ in [
        &[(&["a", "b"][..], "1"), (&["a", "c"], "2")][..],
        &[(&["a", "c"], "2")],
    ] {
        rounds(false, rounds_)
            .world
            .replay(&ExecutionRequest::serial(&request()))
            .unwrap_or_else(|stop| panic!("WAL replay with history parity: {stop:?}"));
    }
}
