//! An ordered piece spends and fails at the same boundary at every width.
use std::cell::Cell;
use worth_exec::{
    CancellationSource, CancellationToken, ChargedBytes, Error, ExecutionBudget,
    ExecutionRequestPolicy::{self, Automatic, Serial},
    NestedBudgetStop, Work,
};

use crate::Failure;

fn widths() -> [ExecutionRequestPolicy; 3] {
    [
        Serial,
        Automatic(2.try_into().unwrap()),
        Automatic(4.try_into().unwrap()),
    ]
}

const BYTE: ChargedBytes = ChargedBytes::new(1);

fn nested_fork(ceiling: u64, fail_left: bool, expected: Failure, units: u64, span: u64) {
    for policy in widths() {
        let work = Work::new(
            policy,
            ExecutionBudget::new(Some(ceiling), None),
            CancellationToken::never(),
        );
        // A singleton leaves helpers free for the inner fork even at width two.
        let answer = work.map_ordered(&[()], |piece, _| {
            piece.nested(ExecutionBudget::UNLIMITED, |scope| {
                scope.fork_join(
                    |left| {
                        left.charge(1, BYTE)?;
                        if fail_left {
                            return Err(Failure::Item(42));
                        }
                        Ok(())
                    },
                    |right| {
                        right.charge(1, BYTE)?;
                        assert_ne!(right.ledger().work_units(), 1, "right evaluator unwound");
                        Ok(())
                    },
                )
            })
        });
        assert_eq!(answer, Err(expected), "{policy:?}");
        let ledger = work.ledger();
        assert_eq!(
            (
                ledger.work_units(),
                ledger.charged_bytes().get(),
                ledger.span_units()
            ),
            (units, units, span),
            "{policy:?}"
        );
    }
}

#[test]
fn a_failed_left_branch_suppresses_a_speculative_right_panic() {
    nested_fork(2, true, Failure::Item(42), 1, 1);
}

#[test]
fn a_right_panic_after_a_speculative_charge_yields_to_the_serial_ceiling() {
    nested_fork(
        1,
        false,
        Failure::Work(Error::WorkCeilingReached { ceiling: 1 }),
        1,
        1,
    );
}

#[test]
fn a_reached_fork_panic_preserves_both_charges_and_the_longer_span() {
    nested_fork(
        2,
        false,
        Failure::Work(Error::WorkerPanicked { index: 0 }),
        2,
        1,
    );
}

#[test]
fn a_panicking_ordered_evaluator_keeps_its_original_index_and_nested_charges() {
    for policy in widths() {
        let work = Work::new(
            policy,
            ExecutionBudget::UNLIMITED,
            CancellationToken::never(),
        );
        let answer = work.speculate_ordered_waves(
            &0,
            &[0, 1, 2],
            |_, _| true,
            |piece, _, &item| {
                piece.nested(ExecutionBudget::UNLIMITED, |child| {
                    child.charge(1, BYTE)?;
                    assert_eq!(item, 0, "unwind after charging");
                    Ok::<_, Error>((1, ()))
                })
            },
            |_, _| false,
            |s, d, ()| {
                *s += d;
                Ok(())
            },
        );
        assert_eq!(
            answer,
            Err(Error::WorkerPanicked { index: 1 }),
            "{policy:?}"
        );
        assert_eq!(work.ledger().work_units(), 2, "{policy:?}");
        assert_eq!(work.ledger().charged_bytes().get(), 2);
    }
}

fn cancel_after_first(ceiling: u64, expected: Error, spent: u64) {
    for policy in widths() {
        let source = CancellationSource::new();
        let work = Work::new(
            policy,
            ExecutionBudget::new(Some(ceiling), None),
            source.token(),
        );
        let answer = work.speculate_ordered_waves(
            &0,
            &[0, 1],
            |_, _| true,
            |child, _, &item| {
                let result = child.charge(1, BYTE);
                if item == 0 {
                    source.cancel();
                }
                result.map(|()| (1, ()))
            },
            |_, _| false,
            |s, d, ()| {
                *s += d;
                Ok(())
            },
        );
        assert_eq!(answer, Err(expected), "{policy:?}");
        let ledger = work.ledger();
        assert_eq!(
            (
                ledger.work_units(),
                ledger.charged_bytes().get(),
                ledger.span_units()
            ),
            (spent, spent, spent),
            "{policy:?}"
        );
        assert_eq!(work.checkpoint(), Err(Error::Cancelled));
    }
}

#[test]
fn cancellation_after_the_first_charge_preserves_the_completed_prefix() {
    cancel_after_first(2, Error::Cancelled, 1);
}

#[test]
fn cancellation_after_the_first_refusal_preserves_the_budget_error() {
    cancel_after_first(0, Error::WorkCeilingReached { ceiling: 0 }, 0);
}

#[test]
fn a_stage_refusal_discards_scratch_but_keeps_its_reads_and_accepted_charges() {
    use std::sync::atomic::{AtomicBool, Ordering};

    for policy in widths() {
        let base = vec![41];
        let work = Work::new(
            policy,
            ExecutionBudget::UNLIMITED,
            CancellationToken::never(),
        );
        let reads = std::cell::RefCell::new(Vec::new());
        let later_failed = AtomicBool::new(false);
        let answer = work.speculate_ordered_waves(
            &base,
            &[1, 2],
            |_, _| true,
            |piece, state, &item| {
                piece.charge(item, BYTE)?;
                if item == 2 {
                    later_failed.store(true, Ordering::Relaxed);
                    return Err(Failure::Item(2));
                }
                Ok((state[0] + 1, state[0]))
            },
            |_, _| false,
            |scratch, proposal, read| {
                scratch.push(proposal);
                reads.borrow_mut().push(read);
                Err::<(), _>(Failure::Item(read))
            },
        );
        assert_eq!(answer, Err(Failure::Item(41)));
        assert_eq!(base, [41]);
        assert_eq!(reads.into_inner(), [41]);
        assert_eq!(later_failed.into_inner(), policy.max_workers().get() > 1);
        assert_eq!(work.ledger().work_units(), 1);
        assert_eq!(work.ledger().charged_bytes(), BYTE);
        assert_eq!(work.ledger().span_units(), 1);
    }
}

#[test]
fn apply_sees_only_the_budget_left_by_its_child() {
    for policy in widths() {
        let work = Work::new(
            policy,
            ExecutionBudget::new(Some(1), Some(BYTE)),
            CancellationToken::never(),
        );
        let charged = Cell::new(None);
        let answer = work.speculate_ordered_waves(
            &0,
            &[1, 0],
            |_, _| true,
            |child, _, &units| {
                child.charge(units, ChargedBytes::new(units))?;
                Ok::<_, Error>((units, ()))
            },
            |_, _| false,
            |s, d, ()| {
                if d == 1 {
                    charged.set(Some(work.charge(1, BYTE)));
                }
                *s += d;
                Ok(())
            },
        );
        assert_eq!(answer, Ok(1));
        assert_eq!(
            charged.get(),
            Some(Err(Error::WorkCeilingReached { ceiling: 1 })),
            "{policy:?}"
        );
        assert_eq!(work.ledger().work_units(), 1);
        assert_eq!(work.ledger().charged_bytes(), BYTE);
    }
}

#[test]
fn a_charge_by_apply_reduces_the_next_items_allowance() {
    for policy in widths() {
        let work = Work::new(
            policy,
            ExecutionBudget::new(Some(2), Some(ChargedBytes::new(2))),
            CancellationToken::never(),
        );
        let answer = work.speculate_ordered_waves(
            &(),
            &[(), ()],
            |_, _| true,
            |child, _, _| {
                child.charge(1, BYTE)?;
                Ok::<_, Error>(((), ()))
            },
            |_, _| false,
            |_, _, ()| {
                work.charge(1, BYTE).unwrap();
                Ok(())
            },
        );
        assert_eq!(
            answer,
            Err(Error::WorkCeilingReached { ceiling: 2 }),
            "{policy:?}"
        );
        let ledger = work.ledger();
        assert_eq!(ledger.work_units(), 2);
        assert_eq!(ledger.span_units(), 2);
        assert_eq!(ledger.charged_bytes().get(), 2);
    }
}

#[test]
fn a_nested_wave_and_its_reentrant_apply_share_the_request_ceiling() {
    for policy in widths() {
        for (units, bytes, expected) in [
            (1, 1, Err(Error::WorkCeilingReached { ceiling: 1 })),
            (2, 1, Err(Error::ByteCeilingReached { ceiling: 1 })),
            (2, 2, Ok(())),
        ] {
            let budget = ExecutionBudget::new(Some(units), Some(ChargedBytes::new(bytes)));
            let request = Work::new(policy, budget, CancellationToken::never());
            let answer = request.nested(ExecutionBudget::UNLIMITED, |scope| {
                scope.speculate_ordered_waves(
                    &(),
                    &[1, 0],
                    |_, _| true,
                    |child, _, &cost| {
                        child.charge(cost, ChargedBytes::new(cost))?;
                        Ok::<_, Error>((cost, ()))
                    },
                    |_, _| false,
                    |_, cost, ()| {
                        if cost == 1 {
                            request.charge(1, BYTE).unwrap();
                        }
                        Ok(())
                    },
                )
            });
            assert_eq!(answer, expected, "{policy:?}, {budget:?}");
            let ledger = request.ledger();
            let spent = 1 + u64::from(expected.is_ok());
            assert_eq!(ledger.work_units(), spent);
            assert_eq!(ledger.charged_bytes().get(), spent);
            assert_eq!(ledger.span_units(), spent);
        }
    }
}

#[test]
fn a_reentered_outer_scope_keeps_its_own_charge_and_refuses_the_whole_inner_debit() {
    for policy in widths() {
        let request = Work::new(
            policy,
            ExecutionBudget::UNLIMITED,
            CancellationToken::never(),
        );
        let answer = request.nested(ExecutionBudget::new(Some(2), None), |outer| {
            outer.nested(ExecutionBudget::UNLIMITED, |inner| {
                outer.charge(2, ChargedBytes::ZERO)?;
                inner.charge(1, BYTE)
            })
        });
        let stop = NestedBudgetStop::WorkCeilingReached { ceiling: 2 };
        assert_eq!(answer, Err(Error::NestedBudgetExceeded(stop)), "{policy:?}");
        assert_eq!(request.ledger().work_units(), 2);
        assert_eq!(request.ledger().charged_bytes(), ChargedBytes::ZERO);
    }
}
