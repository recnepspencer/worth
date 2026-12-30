//! An honest answer is admitted at its exact price, and a forged one is
//! refused for the figure that gives it away.
use std::convert::Infallible;
use std::error::Error;

use fund_workbench::{
    encode_slice, simulate_var, verify_var_result, AdmissionError, MathError, VarInput, VarResult,
    VarScenarioSlice, VarSpec,
};

use super::books::{one_factor, three_factor_spec, Outcome};
use super::slice_frames::fnv1a;

/// 2,000 paths in 30 buckets of 66 or 67, so the 99% rank (1,980) is inside
/// bucket 29 and the tail is bounded, not known.
fn question() -> Result<VarInput, Box<dyn Error>> {
    Ok(VarInput::new(three_factor_spec(2_000, 30)?)?)
}

fn verify(input: &VarInput, answer: &VarResult) -> Result<(), MathError> {
    let mut free = |_| Ok::<(), Infallible>(());
    match verify_var_result(input, &answer.summary, &answer.slices, &mut free) {
        Ok(()) => Ok(()),
        Err(AdmissionError::Refused(error)) => Err(error),
        Err(AdmissionError::Stopped(never)) => match never {},
    }
}

/// The refusal of an honest answer after `edit`.
fn forged(edit: impl FnOnce(&mut VarResult)) -> Result<Option<MathError>, Box<dyn Error>> {
    let input = question()?;
    let mut answer = simulate_var(&input)?;
    edit(&mut answer);
    Ok(verify(&input, &answer).err())
}

/// The refusal after `edit` changes one slice and its digest is made good,
/// as a dishonest worker would.
fn forged_slice(
    bucket: usize,
    edit: impl FnOnce(&mut VarScenarioSlice),
) -> Result<Option<MathError>, Box<dyn Error>> {
    forged(|answer| {
        if let Some(slice) = answer.slices.get_mut(bucket) {
            edit(slice);
            let frame = encode_slice(slice);
            if let Some((body, _)) = frame.split_last_chunk::<8>() {
                slice.digest = fnv1a(body);
            }
        }
    })
}

#[test]
fn honest_answers_of_every_shape_are_admitted() -> Outcome {
    // Tails inside, at the edge of and across buckets, down to one path.
    for (paths, buckets) in [
        (1, 1),
        (2, 1),
        (99, 7),
        (100, 100),
        (101, 101),
        (250, 1),
        (340, 340),
        (1_000, 340),
        (2_000, 30),
        (10_000, 100),
    ] {
        for seed in 0..10 {
            let spec = three_factor_spec(paths, buckets)?;
            let input = VarInput::new(VarSpec { seed, ..spec })?;
            let answer = simulate_var(&input)?;
            assert_eq!(verify(&input, &answer), Ok(()), "{paths} in {buckets}");
        }
    }
    // Portfolios whose VaR and shortfall stop at zero, or straddle it.
    for (delta, gamma) in [(0, 0), (0, 100_000_000), (1_000_000, 100_000_000)] {
        let input = one_factor(0.2, delta, gamma, 1_000, 3)?;
        assert_eq!(verify(&input, &simulate_var(&input)?), Ok(()));
    }
    Ok(())
}

#[test]
fn the_check_costs_a_unit_a_factor_and_slice_and_stops_at_the_first_refusal() -> Outcome {
    let input = question()?;
    let answer = simulate_var(&input)?;
    let run = |budget: u64| {
        let (mut spent, mut calls) = (0, 0_u64);
        let mut charge = |units| {
            calls += 1;
            spent += units;
            if spent > budget {
                Err("over budget")
            } else {
                Ok(())
            }
        };
        let admitted = verify_var_result(&input, &answer.summary, &answer.slices, &mut charge);
        (admitted, calls)
    };
    let exact = 3 + 30;
    assert_eq!(run(exact), (Ok(()), exact));
    for short in 0..exact {
        // The refused charge is the last one made.
        let stopped = Err(AdmissionError::Stopped("over budget"));
        assert_eq!(run(short), (stopped, short + 1));
    }
    Ok(())
}

#[test]
fn risk_figures_out_of_order_are_refused() -> Outcome {
    let below_var = |answer: &mut VarResult| {
        answer.summary.es_99_cents = answer.summary.var_99_cents - 1;
    };
    assert_eq!(forged(below_var)?, Some(MathError::RiskOrder));
    let crossed = |answer: &mut VarResult| {
        answer.summary.var_95_cents = answer.summary.var_99_cents + 1;
    };
    assert_eq!(forged(crossed)?, Some(MathError::RiskOrder));
    let negative = |answer: &mut VarResult| answer.summary.var_95_cents = -1;
    assert_eq!(forged(negative)?, Some(MathError::RiskOrder));
    Ok(())
}

#[test]
fn risk_understated_in_the_right_order_is_refused() -> Outcome {
    // Claiming no risk at all is in order, but the slices show losses there.
    let zeroed = |answer: &mut VarResult| {
        let summary = &mut answer.summary;
        summary.var_99_cents = 0;
        summary.var_95_cents = 0;
        summary.es_99_cents = 0;
        for factor in &mut summary.sensitivities {
            factor.var_99_contribution_cents = 0;
            factor.es_99_contribution_cents = 0;
        }
    };
    assert_eq!(forged(zeroed)?, Some(MathError::VarOutsideBucket));
    // A shortfall equal to the VaR ignores the worse losses past it.
    let flat = |answer: &mut VarResult| {
        let summary = &mut answer.summary;
        summary.es_99_cents = summary.var_99_cents;
        for factor in &mut summary.sensitivities {
            factor.es_99_contribution_cents = factor.var_99_contribution_cents;
        }
    };
    let input = VarInput::new(three_factor_spec(2_000, 100)?)?;
    let mut answer = simulate_var(&input)?;
    flat(&mut answer);
    assert_eq!(
        verify(&input, &answer),
        Err(MathError::ShortfallOutsideTail)
    );
    Ok(())
}

#[test]
fn slices_must_be_complete_and_in_order() -> Outcome {
    let missing = |answer: &mut VarResult| {
        answer.slices.remove(7);
    };
    assert_eq!(
        forged(missing)?,
        Some(MathError::SliceCount {
            expected: 30,
            found: 29
        })
    );
    assert_eq!(
        forged(|answer| answer.slices.swap(4, 5))?,
        Some(MathError::SliceKey {
            expected: 4,
            found: 5
        })
    );
    let repeated = |answer: &mut VarResult| {
        let first = answer.slices.first().copied();
        answer.slices.pop();
        answer.slices.extend(first);
    };
    assert_eq!(
        forged(repeated)?,
        Some(MathError::SliceKey {
            expected: 29,
            found: 0
        })
    );
    Ok(())
}

#[test]
fn a_slice_changed_without_its_digest_is_refused() -> Outcome {
    let nudged = |answer: &mut VarResult| {
        if let Some(slice) = answer.slices.get_mut(3) {
            slice.total_loss_cents += 1;
        }
    };
    assert_eq!(forged(nudged)?, Some(MathError::SliceDigest { bucket: 3 }));
    Ok(())
}

#[test]
fn a_resealed_slice_must_still_describe_its_losses() -> Outcome {
    let refused = Some(MathError::BucketLosses { bucket: 3 });
    assert_eq!(
        forged_slice(3, |slice| slice.total_loss_cents = i128::MAX)?,
        refused
    );
    assert_eq!(
        forged_slice(3, |slice| slice.mean_loss_cents += 1)?,
        refused
    );
    assert_eq!(
        forged_slice(3, |slice| {
            slice.min_loss_cents = slice.max_loss_cents + 1;
        })?,
        refused
    );
    assert_eq!(
        forged_slice(3, |slice| slice.path_count += 1)?,
        Some(MathError::BucketPaths { bucket: 3 })
    );
    assert_eq!(
        forged_slice(3, |slice| slice.horizon_days += 1)?,
        Some(MathError::SliceKey {
            expected: 3,
            found: 3
        })
    );
    Ok(())
}

#[test]
fn buckets_that_overlap_are_refused() -> Outcome {
    // One loss in bucket 3 moves below bucket 2, with its total and mean.
    let lowered = |slice: &mut VarScenarioSlice| {
        let drop = 66 * 1_000_000_000;
        slice.min_loss_cents -= drop;
        slice.total_loss_cents -= i128::from(drop);
        slice.mean_loss_cents -= drop / i64::from(slice.path_count);
    };
    let refusal = forged_slice(3, |slice| {
        assert_eq!(slice.path_count, 66);
        lowered(slice);
    })?;
    assert_eq!(refusal, Some(MathError::BucketOrder { bucket: 3 }));
    Ok(())
}

#[test]
fn an_altered_loss_total_is_refused() -> Outcome {
    // One cent in a bucket of 66 leaves its rounded mean alone, so only the
    // sum over the buckets shows it.
    let shifted = |by: i128| forged_slice(3, move |slice| slice.total_loss_cents += by);
    let refusals = [shifted(1)?, shifted(-1)?];
    assert!(refusals.contains(&Some(MathError::TotalLoss)));
    assert_eq!(
        forged(|answer| answer.summary.total_loss_cents += 1)?,
        Some(MathError::TotalLoss)
    );
    assert_eq!(
        forged(|answer| answer.summary.mean_pnl_cents += 1)?,
        Some(MathError::MeanPnl)
    );
    Ok(())
}

#[test]
fn sensitivities_must_explain_the_portfolio_and_its_risk() -> Outcome {
    let refused = Some(MathError::Sensitivities);
    let edits: [fn(&mut VarResult); 4] = [
        |answer| {
            answer.summary.sensitivities.pop();
        },
        |answer| answer.summary.sensitivities.swap(0, 1),
        |answer| {
            for factor in answer.summary.sensitivities.iter_mut().take(1) {
                factor.var_99_contribution_cents += 1;
            }
        },
        |answer| {
            for factor in answer.summary.sensitivities.iter_mut().take(1) {
                factor.es_99_contribution_cents += 5;
            }
        },
    ];
    for edit in edits {
        assert_eq!(forged(edit)?, refused);
    }
    Ok(())
}

#[test]
fn the_answer_to_another_question_is_refused() -> Outcome {
    let asked = question()?;
    let other = VarInput::new(VarSpec {
        seed: 43,
        ..three_factor_spec(2_000, 30)?
    })?;
    let mut answer = simulate_var(&other)?;
    assert_eq!(verify(&other, &answer), Ok(()));
    assert_eq!(verify(&asked, &answer), Err(MathError::WrongQuestion));
    // Its slices are refused even under the right summary.
    answer.summary = simulate_var(&asked)?.summary;
    assert_eq!(verify(&asked, &answer), Err(MathError::WrongQuestion));
    Ok(())
}

#[test]
fn simulation_can_stop_during_generation_or_tail_replay() -> Outcome {
    let input = question()?;
    for mut left in [1_u64, 2_001] {
        let result = fund_workbench::compute_monte_carlo_var(&input, |units| {
            left = left.checked_sub(units).ok_or("cancelled")?;
            Ok(())
        });
        assert_eq!(result, Err(AdmissionError::Stopped("cancelled")));
    }
    Ok(())
}

#[test]
fn tail_inside_one_bucket_must_include_its_maximum() -> Outcome {
    assert_eq!(
        forged(|answer| {
            let s = &mut answer.summary;
            s.es_99_cents = s.var_99_cents;
            for f in &mut s.sensitivities {
                f.es_99_contribution_cents = f.var_99_contribution_cents;
            }
        })?,
        Some(MathError::ShortfallOutsideTail)
    );
    Ok(())
}
