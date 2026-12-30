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

/// Each triple asks for more units and bytes and supplies the independent
/// local meter decision. Even a denied reservation contributes to demand.
fn metered(work: &Work, code: u64, requests: &[u64]) -> Result<u64, Error> {
    use worth_exec::{Reading, Usage};
    work.lend(|loan| {
        let mut spent = Usage::default();
        let mut asked = Usage::default();
        for request in requests.chunks(3) {
            let [units, bytes, local]: [u64; 3] = request.try_into().unwrap();
            let units = spent.units + units;
            let bytes = ChargedBytes::new(spent.bytes.get() + bytes);
            asked.units = asked.units.max(units);
            asked.bytes = asked.bytes.max(bytes);
            if local == 1
                && units <= loan.unit_ceiling().unwrap()
                && bytes <= loan.byte_ceiling().unwrap()
            {
                spent = Usage { units, bytes };
            }
        }
        (Reading::of_meter(spent, asked).unwrap(), code)
    })
}

fn vectors(name: &str) -> impl Iterator<Item = Vec<u64>> {
    let rows = MODEL
        .split_once(&format!("def {name} : List (List Nat) := ["))
        .unwrap()
        .1
        .split_once("\n]")
        .unwrap()
        .0;
    assert!(!rows.trim().is_empty());
    rows.trim().lines().map(|line| {
        line.trim()
            .trim_end_matches(',')
            .strip_prefix('[')
            .unwrap()
            .strip_suffix(']')
            .unwrap()
            .split(',')
            .map(|n| n.trim().parse().unwrap())
            .collect()
    })
}

#[test]
fn ordered_loans_replay_every_meter_vector() {
    for row in vectors("lendVectors") {
        let (header, requests) = row.split_at(8);
        let [units, bytes, x, y, code, expected, total, memory]: [u64; 8] =
            header.try_into().unwrap();
        for policy in policies() {
            let work = issue_root_work(
                policy,
                crate::budget(Some(units), Some(ChargedBytes::new(bytes))),
                uncancellable_token(),
            );
            let first = [x, y, 1];
            let items = [(3, first.as_slice()), (code, requests)];
            let outputs = work
                .map_ordered(&items, |child, &(value, ops)| {
                    let outcome = match metered(child, value, ops) {
                        Ok(answer) => answer,
                        Err(Error::WorkCeilingReached { ceiling }) if ceiling == units => 1,
                        Err(Error::ByteCeilingReached { ceiling }) if ceiling == bytes => 2,
                        Err(error) => return Err(error),
                    };
                    let paid = child.ledger();
                    Ok((outcome, paid.work_units(), paid.charged_bytes().get()))
                })
                .unwrap();
            assert_eq!(
                outputs,
                [(3, x, y), (expected, total - x, memory - y)],
                "{row:?} {policy:?}"
            );
            assert_eq!(
                (
                    work.ledger().work_units(),
                    work.ledger().charged_bytes().get()
                ),
                (total, memory)
            );
            assert_eq!(work.refused(), matches!(expected, 1 | 2));
            assert_eq!(work.exceeded().is_some(), work.refused());
        }
    }
}

fn tree(work: &Work, [x, y, a, d, q]: [u64; 5]) -> Result<(), Error> {
    let scope = crate::budget(Some(8), Some(ChargedBytes::new(104)));
    work.nested(scope, |child| {
        child.map_ordered(&[false, true], |piece, &loan| {
            if loan {
                metered(piece, 3, &[y, d, 1, 0, q - d, 0]).map(drop)
            } else {
                piece.charge(x, ChargedBytes::new(a))
            }
        })
    })?;
    work.checkpoint()?;
    work.charge(1, ChargedBytes::new(3))
}

#[test]
fn ordered_work_replay_matches_lean_and_direct_settlement_at_every_prefix() {
    for row in vectors("treeVectors") {
        let [units, bytes, prior, x, y, a, d, q, ok, total, span, memory]: [u64; 12] =
            row.try_into().unwrap();
        let input = [x, y, a, d, q];
        let mut serial = None;
        for policy in policies() {
            let run = |u, b| {
                issue_root_work(
                    policy,
                    crate::budget(Some(u), Some(ChargedBytes::new(b))),
                    uncancellable_token(),
                )
            };
            let origin = run(100, 200);
            let (result, cost) = origin.record_cost(|| tree(&origin, input));
            result.unwrap();
            let target = run(units, bytes);
            target.charge(2, ChargedBytes::new(prior)).unwrap();
            let adopted = target.replay_cost(&cost.unwrap()).unwrap();
            let ledger = target.ledger();
            assert_eq!(
                (
                    u64::from(adopted),
                    ledger.work_units(),
                    ledger.span_units(),
                    ledger.charged_bytes().get()
                ),
                (ok, total, span, memory),
                "{policy:?}"
            );
            assert!(!target.refused());
            assert_eq!(target.refusals().seen(), 0);
            let result = if adopted {
                Ok(())
            } else {
                tree(&target, input)
            };
            let direct = run(units, bytes);
            direct.charge(2, ChargedBytes::new(prior)).unwrap();
            let expected = (tree(&direct, input), direct.ledger());
            assert_eq!((result, target.ledger()), expected);
            assert_eq!(*serial.get_or_insert(expected), expected);
        }
    }
}
