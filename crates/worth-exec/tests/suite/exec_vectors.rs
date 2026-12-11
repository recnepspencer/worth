//! Replay the input and output lists proved in Lean through both public APIs.
use worth_exec::{CancellationToken, ChargedBytes, Error, ExecutionBudget, Work};

use crate::{policies, Failure};

const MODEL: &str = include_str!("../../../../proofs/lean/exec_determinism/ExecDeterminism.lean");

fn list(name: &str) -> Vec<u64> {
    let start = format!("def {name} : List Nat := [");
    MODEL
        .lines()
        .find_map(|line| line.strip_prefix(&start))
        .unwrap()
        .strip_suffix(']')
        .unwrap()
        .split(',')
        .map(|n| n.trim().parse().unwrap())
        .collect()
}

fn observe(answer: Result<Vec<u64>, Failure>, work: &Work) -> Vec<u64> {
    let ceiling = work.budget().work_units().unwrap();
    let mut out = match answer {
        Err(Failure::Work(Error::WorkCeilingReached { ceiling: limit })) if limit == ceiling => {
            vec![99]
        }
        Err(Failure::Item(4)) => vec![98],
        result => {
            let mut values = result.expect("unexpected execution error");
            values.push(0);
            values
        }
    };
    out.push(ceiling - work.ledger().work_units());
    out
}

#[test]
fn ordered_maps_and_conflicting_waves_replay_the_proved_vectors() {
    let first = list("firstWave");
    let second = list("secondWave");
    let items = [first.clone(), second.clone()].concat();
    for policy in policies() {
        let budget = |n| {
            Work::new(
                policy,
                ExecutionBudget::new(Some(n), None),
                CancellationToken::never(),
            )
        };
        let mut mapped = Vec::new();
        for input in [&first, &second] {
            let work = budget(7);
            let result = work.map_ordered(input, |child, &i| {
                child.charge(i, ChargedBytes::ZERO)?;
                Ok(i * i)
            });
            mapped.extend(observe(result, &work));
        }
        assert_eq!(mapped, list("mapVector"));

        let mut waves = Vec::new();
        for n in [15, 10] {
            let work = budget(n);
            let result = work.speculate_ordered_waves(
                &Vec::<u64>::new(),
                &items,
                |state, &i| i != second[0] || state.len() >= first.len(),
                |child, state, &i| {
                    child.charge(i, ChargedBytes::ZERO)?;
                    if i == 4 && !state.contains(&3) {
                        return Err(Failure::Item(4));
                    }
                    let delta = if state.contains(&i) { 10 + i } else { i };
                    Ok((delta, delta))
                },
                |prior, i| prior.contains(i),
                Vec::push,
            );
            waves.extend(observe(result, &work));
        }
        assert_eq!(waves, list("waveVector"));
    }
}
