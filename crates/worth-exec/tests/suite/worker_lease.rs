//! Nested operations share one request's workers: they never run more
//! pieces at once than the policy allows, never wait for a worker, and
//! answer exactly as serial.
use std::sync::atomic::{AtomicUsize, Ordering};

use worth_exec::{issue_root_work, unbounded_budget, uncancellable_token};
use worth_exec::{ChargedBytes, Error, ExecutionRequestPolicy, Work};

use crate::policies;

/// Pieces running right now, and the most that ever ran at once.
#[derive(Default)]
struct Concurrency {
    running: AtomicUsize,
    peak: AtomicUsize,
}

impl Concurrency {
    fn leaf(&self, work: &Work, value: u64) -> Result<u64, Error> {
        let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
        self.peak.fetch_max(now, Ordering::SeqCst);
        let mixed = (0..2_000u64).fold(value, |acc, step| acc.wrapping_mul(31).wrapping_add(step));
        self.running.fetch_sub(1, Ordering::SeqCst);
        work.charge(1, ChargedBytes::ZERO)?;
        Ok(mixed % 1_000)
    }
}

fn nested_maps(work: &Work, concurrency: &Concurrency) -> Result<Vec<u64>, Error> {
    let outer: Vec<u64> = (0..6).collect();
    work.map_ordered(&outer, |work, &a| {
        let middle: Vec<u64> = (0..5).map(|b| a * 10 + b).collect();
        let sums = work.map_ordered(&middle, |work, &b| {
            let inner: Vec<u64> = (0..4).map(|c| b * 10 + c).collect();
            let leaves = work.map_ordered(&inner, |work, &c| concurrency.leaf(work, c))?;
            Ok::<_, Error>(leaves.iter().sum::<u64>())
        })?;
        Ok(sums.iter().sum())
    })
}

#[test]
fn nested_maps_never_run_more_pieces_at_once_than_the_policy_allows() {
    let serial = {
        let work = issue_root_work(policies()[0], unbounded_budget(), uncancellable_token());
        (nested_maps(&work, &Concurrency::default()), work.ledger())
    };
    for policy in policies() {
        let concurrency = Concurrency::default();
        let work = issue_root_work(policy, unbounded_budget(), uncancellable_token());
        assert_eq!(
            (nested_maps(&work, &concurrency), work.ledger()),
            serial,
            "{policy:?}"
        );
        let peak = concurrency.peak.load(Ordering::SeqCst);
        assert!(
            peak <= policy.max_workers().get(),
            "{policy:?} ran {peak} at once"
        );
    }
}

#[test]
fn deeply_nested_maps_finish_with_one_or_two_workers() {
    fn tree(work: &Work, depth: u32) -> Result<u64, Error> {
        if depth == 0 {
            work.charge(1, ChargedBytes::ZERO)?;
            return Ok(1);
        }
        let first = work.map_ordered(&[depth, depth], |w, &d| tree(w, d - 1))?;
        let spread = work.map_ordered(&[depth, depth], |w, &d| tree(w, d - 1))?;
        Ok(first.iter().sum::<u64>() + spread.iter().sum::<u64>())
    }
    for workers in [1, 2] {
        let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
        let work = issue_root_work(policy, unbounded_budget(), uncancellable_token());
        assert_eq!(tree(&work, 6), Ok(4_096), "{workers} workers");
        assert_eq!(work.ledger().work_units(), 4_096);
        // Each level's two maps run their sides side by side, one after
        // the other: the span doubles per level while the work quadruples.
        assert_eq!(work.ledger().span_units(), 64);
    }
}

#[test]
fn a_ceiling_met_inside_a_nested_map_answers_the_serial_refusal() {
    // A serial run reaches the second item with five units left, so the
    // inner charge passes the work ceiling first. A speculative run of the
    // second item started with the whole budget, where only the byte
    // ceiling refuses; that answer must not be kept.
    let budget = crate::budget(Some(100), Some(ChargedBytes::new(5)));
    for policy in policies() {
        let work = issue_root_work(policy, budget, uncancellable_token());
        let answer = work.map_ordered(&[0u8, 1], |work, &item| {
            if item == 0 {
                return work.charge(95, ChargedBytes::ZERO);
            }
            work.map_ordered(&[()], |work, ()| work.charge(10, ChargedBytes::new(10)))
                .map(drop)
        });
        assert_eq!(
            answer,
            Err(Error::WorkCeilingReached { ceiling: 100 }),
            "{policy:?}"
        );
        assert_eq!(work.ledger().work_units(), 95);
    }
}

#[test]
fn saturated_waves_preserve_every_leaf_and_the_serial_meter_prefix() {
    use worth_exec::{Reading, Usage};

    let outer: Vec<u64> = (0..257).collect();
    let expected: Vec<u64> = (0..257 * 3 * 5).collect();
    for width in 2..=8 {
        let policy = ExecutionRequestPolicy::Automatic(width.try_into().unwrap());
        for limit in [917, 257 * 3 * 5] {
            let work = issue_root_work(
                policy,
                crate::budget(Some(limit), None),
                uncancellable_token(),
            );
            let gate = std::sync::Barrier::new(width);
            let answer = work.map_ordered(&outer, |parent, &a| {
                // Saturate every slot before any worker submits its children.
                if a < width as u64 {
                    gate.wait();
                }
                parent.map_ordered(&[0, 1, 2], |middle, &b| {
                    middle.map_ordered(&[0, 1, 2, 3, 4], |leaf, &c| {
                        let unit = Usage {
                            units: 1,
                            bytes: ChargedBytes::new(3),
                        };
                        let reading = Reading::of_meter(unit, unit)?;
                        leaf.lend(|_| (reading, (a * 3 + b) * 5 + c))
                    })
                })
            });
            if limit == 917 {
                let stop = Error::WorkCeilingReached { ceiling: limit };
                assert_eq!(answer, Err(stop));
                assert_eq!(work.first_stop(), Some(stop));
            } else {
                assert_eq!(answer.unwrap().concat().concat(), expected);
                assert_eq!(work.first_stop(), None);
            }
            assert_eq!(work.ledger().work_units(), limit);
            assert_eq!(work.ledger().charged_bytes().get(), 3 * limit);
            assert_eq!(work.ledger().span_units(), 1);
        }
    }
}

#[test]
fn cancellation_seen_by_an_inner_helper_survives_swallowed_results() {
    use worth_exec::CancellationSource;
    let source = CancellationSource::new();
    let work = issue_root_work(
        ExecutionRequestPolicy::Automatic(3.try_into().unwrap()),
        unbounded_budget(),
        source.token(),
    );
    let gate = std::sync::Barrier::new(2);
    let answer = work.map_ordered(&[()], |parent, ()| {
        let result = parent.map_ordered(&[0, 1], |leaf, &i| {
            leaf.charge(1, ChargedBytes::ZERO)?;
            gate.wait();
            if i == 0 {
                source.cancel();
                assert_eq!(leaf.checkpoint(), Err(Error::Cancelled));
            }
            Ok::<_, Error>(())
        });
        assert_eq!(result, Err(Error::Cancelled));
        Ok::<_, Error>(())
    });
    assert_eq!(answer, Err(Error::Cancelled));
    assert_eq!(work.first_stop(), Some(Error::Cancelled));
    assert_eq!(work.ledger().work_units(), 1);
}

#[test]
fn simultaneous_roots_share_callers_and_helpers_but_keep_independent_ledgers() {
    use std::sync::Barrier;
    use worth_exec::SharedWorkers;
    for policy in policies() {
        let team = SharedWorkers::new(policy);
        let start = Barrier::new(8);
        let concurrency = Concurrency::default();
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    let work = team.issue_root_work(unbounded_budget(), uncancellable_token());
                    let caller = std::thread::current().id();
                    start.wait();
                    let values = work
                        .map_ordered(&[1; 64], |item, value| {
                            if policy == ExecutionRequestPolicy::Serial {
                                assert_eq!(caller, std::thread::current().id());
                            }
                            concurrency.leaf(item, *value)
                        })
                        .unwrap();
                    assert_eq!(values.len(), 64);
                    assert_eq!(work.ledger().work_units(), 64);
                });
            }
        });
        assert!(concurrency.peak.load(Ordering::SeqCst) <= policy.max_workers().get());
        // Once idle the whole configured width is available again, even
        // when each callback opens another root on the saturated team.
        let width = policy.max_workers().get();
        let gate = Barrier::new(width);
        let root = team.issue_root_work(unbounded_budget(), uncancellable_token());
        root.map_ordered(&vec![(); width], |_, ()| {
            gate.wait();
            team.issue_root_work(unbounded_budget(), uncancellable_token())
                .map_ordered(&[()], |_, ()| Ok::<_, Error>(()))
        })
        .unwrap();
    }
}

#[test]
fn cancelling_a_waiting_root_does_not_wait_for_the_active_batch() {
    use std::sync::mpsc;
    use std::time::Duration;
    use worth_exec::{CancellationSource, SharedWorkers};
    let team = SharedWorkers::new(ExecutionRequestPolicy::Serial);
    let source = CancellationSource::new();
    let (started, wait) = mpsc::channel();
    let (done, result) = mpsc::channel();
    std::thread::scope(|scope| {
        let active = team.issue_root_work(unbounded_budget(), uncancellable_token());
        active
            .run_admitted(|| {
                scope.spawn(|| {
                    let waiting = team.issue_root_work(unbounded_budget(), source.token());
                    started.send(()).unwrap();
                    done.send(waiting.map_ordered(&[()], |_, ()| Ok::<_, Error>(())))
                        .unwrap();
                });
                wait.recv().unwrap();
                let before = result.recv_timeout(Duration::from_millis(30));
                source.cancel();
                assert_eq!(before, Err(mpsc::RecvTimeoutError::Timeout));
                assert_eq!(
                    result.recv_timeout(Duration::from_secs(5)).unwrap(),
                    Err(Error::Cancelled)
                );
                Ok::<_, Error>(())
            })
            .unwrap();
    });
}

#[test]
fn a_saturated_map_recruits_a_finished_sibling_for_its_remaining_items() {
    use std::sync::Barrier;
    use std::thread;
    use worth_exec::SharedWorkers;

    let team = SharedWorkers::new(ExecutionRequestPolicy::Automatic(3.try_into().unwrap()));
    let root = || team.issue_root_work(unbounded_budget(), uncancellable_token());
    let caller = thread::current().id();
    let full = Barrier::new(3);
    let release = Barrier::new(3);
    let together = Barrier::new(2);
    let workers = root()
        .map_ordered(&[(); 3], |outer, _| {
            full.wait();
            if thread::current().id() != caller {
                release.wait();
                return Ok::<_, Error>(Vec::new());
            }
            outer.map_ordered(&[0, 1, 2], |_, &index| {
                if index == 0 {
                    // Both helpers are busy at entry. Join the team from a
                    // different thread to witness a slot actually being returned.
                    thread::scope(|scope| {
                        let waiter = scope.spawn(|| root().run_admitted(|| Ok::<_, Error>(())));
                        release.wait();
                        waiter.join().unwrap().unwrap();
                    });
                } else {
                    together.wait();
                }
                Ok(thread::current().id())
            })
        })
        .unwrap()
        .concat();
    assert_eq!(workers[0], caller);
    assert_ne!(workers[1], workers[2]);
}

#[test]
fn nested_checked_maps_and_each_new_wave_can_speculate_at_their_opening() {
    let policy = ExecutionRequestPolicy::Automatic(2.try_into().unwrap());
    let work = issue_root_work(policy, unbounded_budget(), uncancellable_token());
    let observed = work.map_ordered(&[()], |child, ()| {
        // Validation only runs for speculative attempts. A spare slot is
        // available at the start of the map and again at each wave.
        let mut checked = Vec::new();
        child.map_ordered_checked(
            &[0, 1],
            |_, _| Ok::<_, Error>(()),
            |&item| {
                checked.push(item);
                true
            },
        )?;
        let validations = AtomicUsize::new(0);
        let count = child.speculate_ordered_waves(
            &0,
            &[0, 0, 2, 2],
            |count, ready_at| count >= ready_at,
            |_, _, _| Ok::<_, Error>(((), ())),
            |_, _| {
                validations.fetch_add(1, Ordering::Relaxed);
                false
            },
            |count, (), ()| {
                *count += 1;
                Ok(())
            },
        )?;
        Ok::<_, Error>((checked, count, validations.into_inner()))
    });
    assert_eq!(observed, Ok(vec![(vec![0, 1], 4, 2)]));
}
