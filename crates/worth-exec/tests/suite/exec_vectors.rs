//! Replay the input and output lists proved in Lean through both public APIs.
use worth_exec::{issue_root_work, uncancellable_token};
use worth_exec::{ChargedBytes, Error, Work};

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
    let ceiling = work.work_unit_ceiling().unwrap();
    let mut out = match answer {
        Err(Failure::Work(Error::WorkCeilingReached { ceiling: limit })) if limit == ceiling => {
            vec![99]
        }
        Err(Failure::Item(4)) => vec![98],
        Err(Failure::Item(7)) => vec![97],
        result => {
            let mut values = result.expect("unexpected execution error");
            values.push(0);
            values
        }
    };
    out.push(ceiling - work.ledger().work_units());
    out
}

fn run_keys(work: &Work, items: &[u64], ready: impl Fn(&Vec<u64>, &u64) -> bool) -> Vec<u64> {
    let result = work.speculate_ordered_waves(
        &Vec::new(),
        items,
        ready,
        |child, state, &i| {
            child.charge(i, ChargedBytes::ZERO)?;
            if i == 4 && !state.contains(&3) {
                return Err(Failure::Item(4));
            }
            let interval = i..i + 1;
            let found = state.iter().any(|key| interval.contains(key));
            Ok((if found { 10 + i } else { i }, interval))
        },
        |writes, interval| writes.iter().any(|key| interval.contains(key)),
        |state, proposal, interval| {
            if interval.start == 7 {
                return Err(Failure::Item(7));
            }
            let write = if proposal == 5 { 6 } else { proposal };
            state.push(write);
            Ok(write)
        },
    );
    observe(result, work)
}

#[test]
fn ordered_maps_and_conflicting_waves_replay_the_proved_vectors() {
    let first = list("firstWave");
    let second = list("secondWave");
    let items = [first.clone(), second.clone()].concat();
    for policy in policies() {
        let budget =
            |n| issue_root_work(policy, crate::budget(Some(n), None), uncancellable_token());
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
            waves.extend(run_keys(&budget(n), &items, |state, &i| {
                i != second[0] || state.len() >= first.len()
            }));
        }
        assert_eq!(waves, list("waveVector"));

        let mut stages = Vec::new();
        for input in ["insertionWave", "refusalWave"] {
            stages.extend(run_keys(&budget(27), &list(input), |_, _| true));
        }
        assert_eq!(stages, list("stageVector"), "{policy:?}");
    }
}

/// Each script of charges runs under a ceiling of 5 and hides every refusal.
/// The work still knows it stopped, and what a refused charge left unspent.
#[test]
fn hidden_refusals_replay_the_proved_decision_vector() {
    let mut observed = Vec::new();
    let charges = list("chargeVector");
    for script in charges.split(|&units| units == 0) {
        if script.is_empty() {
            continue;
        }
        let work = issue_root_work(
            policies()[0],
            crate::budget(Some(5), None),
            uncancellable_token(),
        );
        for &units in script {
            let _hidden = work.charge(units, ChargedBytes::ZERO);
        }
        let decision: Result<Vec<u64>, Failure> = match work.exceeded() {
            Some(stop) => Err(Failure::Work(stop)),
            None => Ok(Vec::new()),
        };
        observed.extend(observe(decision, &work));
    }
    assert_eq!(observed, list("decisionVector"));
}
