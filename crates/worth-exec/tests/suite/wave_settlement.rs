//! Ordered settlement keeps only the work the serial prefix would do.
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use worth_exec::{
    CancellationSource, CancellationToken, CanonicalBytes, ChargedBytes, Error, ExecutionBudget,
    ExecutionRequestPolicy, Reduce, ReductionTree, Work,
};

use crate::{policies, Failure};

fn automatic(workers: usize) -> ExecutionRequestPolicy {
    ExecutionRequestPolicy::Automatic(workers.try_into().unwrap())
}

#[test]
fn an_unready_head_runs_alone_and_a_collision_preserves_later_independent_work() {
    let work = Work::new(
        automatic(2),
        ExecutionBudget::UNLIMITED,
        CancellationToken::never(),
    );
    let observed = Mutex::new(Vec::new());
    let answer = work.speculate_ordered_waves(
        &Vec::new(),
        &[0, 1, 1, 2],
        |_, &key| key != 0,
        |child, state, &key| {
            observed.lock().unwrap().push((key, state.len()));
            child.charge(1, ChargedBytes::ZERO)?;
            Ok::<_, Error>(((key, state.contains(&(key, false))), key))
        },
        |prior, key| prior.contains(key),
        |state, value, key| {
            state.push(value);
            Ok(key)
        },
    );
    assert_eq!(
        answer,
        Ok(vec![(0, false), (1, false), (1, true), (2, false)])
    );
    let mut attempts = observed.into_inner().unwrap();
    attempts.sort();
    assert_eq!(attempts, [(0, 0), (1, 1), (1, 1), (1, 2), (2, 1)]);
    assert_eq!(work.ledger().span_units(), 2);
}

#[test]
fn a_no_op_preserves_reuse_and_an_extra_write_invalidates_only_its_reader() {
    for policy in policies().into_iter().chain([automatic(1)]) {
        let work = Work::new(
            policy,
            ExecutionBudget::UNLIMITED,
            CancellationToken::never(),
        );
        let attempts = Mutex::new(Vec::new());
        let accepted = std::cell::RefCell::new(Vec::new());
        let result = work.speculate_ordered_waves(
            &Vec::new(),
            &[('a', 'z'), ('b', 'a'), ('c', 'x')],
            |_, _| true,
            |child, state, &(item, key)| {
                attempts.lock().unwrap().push(item);
                let found = state.contains(&key);
                child.charge(if found { 2 } else { 1 }, ChargedBytes::ZERO)?;
                let proposal = if found { 'd' } else { item };
                Ok::<_, Error>((proposal, (key, found)))
            },
            |writes: &[Vec<char>], (key, _)| writes.iter().any(|set| set.contains(key)),
            |state, proposal, read| {
                accepted.borrow_mut().push((proposal, read));
                let writes = match proposal {
                    'a' => vec![],
                    'b' => vec!['b', 'x'],
                    other => vec![other],
                };
                state.extend(&writes);
                Ok(writes)
            },
        );
        assert_eq!(result, Ok(vec!['b', 'x', 'd']));
        assert_eq!(
            accepted.into_inner(),
            [('a', ('z', false)), ('b', ('a', false)), ('d', ('x', true))]
        );
        assert_eq!(work.ledger().work_units(), 4);
        let mut calls = attempts.into_inner().unwrap();
        calls.sort();
        let mut expected = vec!['a', 'b', 'c'];
        if policy.max_workers().get() > 1 {
            expected.push('c');
        }
        assert_eq!(calls, expected);
    }
}

#[test]
fn a_retry_replaces_its_footprint_for_every_later_candidate() {
    for policy in policies().into_iter().chain([automatic(1)]) {
        let work = Work::new(
            policy,
            ExecutionBudget::UNLIMITED,
            CancellationToken::never(),
        );
        let state = work.speculate_ordered_waves(
            &0_u64,
            &[1, 2, 4],
            |_, _| true,
            |child, state, &item| {
                let reads = item / 2;
                let writes = if reads == 0 || state & reads != 0 {
                    item
                } else {
                    0
                };
                child.charge(writes, ChargedBytes::new(writes))?;
                Ok::<_, Error>((writes, reads))
            },
            |prior, reads| prior.iter().any(|writes| writes & reads != 0),
            |state, writes, _| {
                *state |= writes;
                Ok(writes)
            },
        );
        assert_eq!(state, Ok(7));
        assert_eq!(work.ledger().work_units(), 7);
        assert_eq!(work.ledger().charged_bytes().get(), 7);
        assert_eq!(work.ledger().span_units(), 4);
    }
}

#[test]
fn a_stale_error_cannot_hide_the_first_real_failure_or_prefix_budget_stop() {
    for policy in policies() {
        for ceiling in [5, 10] {
            let work = Work::new(
                policy,
                ExecutionBudget::new(Some(ceiling), None),
                CancellationToken::never(),
            );
            let answer = work.speculate_ordered_waves(
                &0,
                &[0, 1, 2, 3],
                |_, _| true,
                |child, &state, &item| {
                    child.charge(2, ChargedBytes::ZERO)?;
                    if state != item || item >= 2 {
                        return Err(Failure::Item(item));
                    }
                    Ok((1, ()))
                },
                |_, _| false,
                |state, delta, ()| {
                    *state += delta;
                    Ok(())
                },
            );
            if ceiling == 5 {
                assert_eq!(
                    answer,
                    Err(Failure::Work(Error::WorkCeilingReached { ceiling }))
                );
                assert_eq!(work.ledger().work_units(), 4);
            } else {
                assert_eq!(answer, Err(Failure::Item(2)));
                assert_eq!(work.ledger().work_units(), 6);
            }
        }
    }
}

#[test]
fn a_smaller_serial_allowance_rechecks_a_success_even_without_a_conflict() {
    for policy in policies() {
        let work = Work::new(
            policy,
            ExecutionBudget::new(None, Some(ChargedBytes::new(7))),
            CancellationToken::never(),
        );
        let answer = work.speculate_ordered_waves(
            &Vec::new(),
            &[4, 6, 2],
            |_, _| true,
            |child, _, &bytes| {
                let accepted = child.charge(1, ChargedBytes::new(bytes)).is_ok();
                Ok::<_, Error>((accepted, ()))
            },
            |_, _| false,
            |state, value, ()| {
                state.push(value);
                Ok(())
            },
        );
        assert_eq!(answer, Ok(vec![true, false, true]));
        assert_eq!(work.ledger().charged_bytes().get(), 6);
        assert_eq!(work.ledger().work_units(), 2);
    }
}

// Exercise every permit without relying on scheduler timing or an unbounded barrier.
#[derive(Default)]
struct Pair(Mutex<usize>, Condvar);

impl Pair {
    fn meet(&self) {
        let mut count = self.0.lock().unwrap();
        *count += 1;
        self.1.notify_all();
        let (count, _) = self
            .1
            .wait_timeout_while(count, Duration::from_secs(5), |n| *n < 2)
            .unwrap();
        assert!(*count >= 2);
    }
}

#[test]
fn evaluator_panics_are_indexed_in_the_original_input_and_return_every_helper() {
    for earlier_error in [true, false] {
        let work = Work::new(
            automatic(2),
            ExecutionBudget::UNLIMITED,
            CancellationToken::never(),
        );
        let pair = Pair::default();
        let answer = work.speculate_ordered_waves(
            &0,
            &[0, 1, 2],
            |&state, &item| item == 0 || state > 0,
            |child, _, &item| {
                child.charge(1, ChargedBytes::ZERO)?;
                if item > 0 {
                    pair.meet();
                }
                if earlier_error && item == 1 {
                    return Err(Failure::Item(item));
                }
                assert_eq!(item, 0, "evaluator failed");
                Ok((1, ()))
            },
            |_, _| false,
            |state, delta, ()| {
                *state += delta;
                Ok(())
            },
        );
        let expected = if earlier_error {
            Failure::Item(1)
        } else {
            Failure::Work(Error::WorkerPanicked { index: 1 })
        };
        assert_eq!(answer, Err(expected));
        assert_eq!(work.ledger().work_units(), 2);
        let again = Pair::default();
        assert_eq!(
            work.map_ordered(&[1, 2], |_, &i| {
                again.meet();
                Ok::<_, Error>(i)
            }),
            Ok(vec![1, 2])
        );
    }
}

#[test]
fn mid_wave_cancellation_joins_both_workers_and_latches_the_request_stop() {
    let source = CancellationSource::new();
    let work = Work::new(automatic(2), ExecutionBudget::UNLIMITED, source.token());
    let pair = Pair::default();
    let finished = Mutex::new(Vec::new());
    let answer = work.speculate_ordered_waves(
        &0,
        &[1, 2],
        |_, _| true,
        |child, _, &item| {
            pair.meet();
            source.cancel();
            let _ignored = child.checkpoint();
            finished.lock().unwrap().push(item);
            Ok::<_, Error>((item, ()))
        },
        |_, _| false,
        |state, value, ()| {
            *state += value;
            Ok(())
        },
    );
    assert_eq!(answer, Err(Error::Cancelled));
    assert_eq!(work.check_stop(), Err(Error::Cancelled));
    let mut joined = finished.into_inner().unwrap();
    joined.sort();
    assert_eq!(joined, [1, 2]);
}

#[derive(Clone)]
struct Total(u64);
impl CanonicalBytes for Total {
    fn write_canonical(&self, out: &mut Vec<u8>) {
        self.0.write_canonical(out);
    }
}
impl Reduce<u64> for Total {
    fn lift(value: &u64) -> Self {
        Self(*value)
    }
    fn combine(left: &Self, right: &Self) -> Self {
        Self(left.0 + right.0)
    }
}

#[test]
fn a_full_lease_runs_nested_maps_and_parallel_tree_builds_inline() {
    let run = |policy| {
        let work = Work::new(
            policy,
            ExecutionBudget::UNLIMITED,
            CancellationToken::never(),
        );
        let result = work.speculate_ordered_waves(
            &Vec::new(),
            &[3_u64, 7],
            |_, _| true,
            |child, _, &factor| {
                let keys: Vec<_> = (0..512_u64).collect();
                let pairs = child.map_ordered(&keys, |piece, &key| {
                    piece.charge(1, ChargedBytes::new(8))?;
                    Ok::<_, Error>((key, key * factor))
                })?;
                let tree = ReductionTree::<_, _, Total>::build(child, pairs)?;
                Ok::<_, Error>((tree.value().unwrap().0, ()))
            },
            |_, _| false,
            |state, value, ()| {
                state.push(value);
                Ok(())
            },
        );
        (result, work.ledger())
    };
    let serial = run(ExecutionRequestPolicy::Serial);
    assert_eq!(serial.0, Ok(vec![392448, 915712]));
    assert_eq!(serial.1.work_units(), 2048);
    assert_eq!(run(automatic(2)), serial);
}
