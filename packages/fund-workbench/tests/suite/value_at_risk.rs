//! The simulation against closed forms, its own order statistics and an
//! independent draw of its normals.
use std::error::Error;
use std::f64::consts::TAU;

use fund_workbench::{
    simulate_var, CovarianceMatrix, ExposureVector, MathError, VarInput, VarResult, VarSpec,
    MAX_BUCKETS, MAX_PATHS,
};

use super::books::{one_factor, real, relative_error, three_factor_spec, three_factors, Outcome};

/// The standard normal's 99% quantile, and its density there over 1%.
const Z_99: f64 = 2.326_347_874_040_841;
const SHORTFALL_99: f64 = 2.665_214_220_345_808;
const CONVERGENCE: f64 = 0.015;

#[test]
fn one_factor_risk_converges_to_the_gaussian_closed_form() -> Outcome {
    // $1m at 20% over a year: a standard deviation of $200k.
    let input = one_factor(0.20, 100_000_000, 0, 50_000, 42)?;
    let risk = simulate_var(&input)?.summary;
    let sigma = 20_000_000.0;
    assert!(relative_error(risk.var_99_cents, Z_99 * sigma)? < CONVERGENCE);
    assert!(relative_error(risk.es_99_cents, SHORTFALL_99 * sigma)? < CONVERGENCE);
    assert_eq!(risk, simulate_var(&input)?.summary);
    Ok(())
}

#[test]
fn three_factor_risk_converges_to_the_gaussian_closed_form() -> Outcome {
    let deltas = [150_000_000, -70_000_000, 40_000_000];
    let input = VarInput::new(VarSpec {
        exposures: vec![ExposureVector {
            delta_cents: deltas.to_vec(),
            gamma_cents: vec![0; 3],
        }],
        ..three_factor_spec(50_000, 100)?
    })?;
    // The variance of the sum, written out from the volatilities (0.20, 0.12,
    // 0.30) and correlations (0.6, -0.3, 0.1), over 10 of 252 days.
    let [a, b, c] = [1.5e8 * 0.20, -0.7e8 * 0.12, 0.4e8 * 0.30];
    let annual = a * a + b * b + c * c + 2.0 * (0.6 * a * b - 0.3 * a * c + 0.1 * b * c);
    let sigma = (annual * 10.0 / 252.0_f64).sqrt();
    let answer = simulate_var(&input)?;
    let risk = &answer.summary;
    assert!(relative_error(risk.var_99_cents, Z_99 * sigma)? < CONVERGENCE);
    assert!(relative_error(risk.es_99_cents, SHORTFALL_99 * sigma)? < CONVERGENCE);
    assert_eq!(answer, simulate_var(&input)?);
    Ok(())
}

#[test]
fn a_short_gamma_book_converges_to_the_chi_squared_closed_form() -> Outcome {
    // The loss is 50m cents * 0.2^2 * z^2, and z^2 is chi-squared with one
    // degree of freedom: mean 1 and 99% quantile 6.634897.
    let short = simulate_var(&one_factor(0.20, 0, -100_000_000, 50_000, 42)?)?.summary;
    assert!(relative_error(short.var_99_cents, 2e6 * 6.634_897)? < 0.03);
    assert!(relative_error(short.mean_pnl_cents, -2e6)? < 0.02);
    // The same book held long cannot lose, so nothing is at risk.
    let long = simulate_var(&one_factor(0.20, 0, 100_000_000, 50_000, 42)?)?.summary;
    assert_eq!(long.mean_pnl_cents, -short.mean_pnl_cents);
    assert_eq!(
        (long.var_95_cents, long.var_99_cents, long.es_99_cents),
        (0, 0, 0)
    );
    Ok(())
}

/// SplitMix64 from its published reference code.
fn splitmix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let z = *state;
    let z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// The top 53 bits of a draw.
fn top_bits(draw: u64) -> Result<f64, Box<dyn Error>> {
    real(i64::try_from(draw >> 11)?)
}

#[test]
fn the_normals_are_box_muller_over_splitmix64() -> Outcome {
    let two_pow_53 = 9_007_199_254_740_992.0;
    let identity = [
        vec![1.0, 0.0, 0.0],
        vec![0.0, 1.0, 0.0],
        vec![0.0, 0.0, 1.0],
    ];
    let covariance = CovarianceMatrix::from_correlation(&[1.0; 3], &identity)?;
    // The reference generator's published output for this seed.
    assert_eq!(splitmix(&mut 1_234_567), 6_457_827_717_110_365_317);
    for seed in 0..2_000_u64 {
        // One path of independent unit factors, each long 10^13 cents, so
        // each factor's loss spells out thirteen digits of its normal.
        let input = VarInput::new(VarSpec {
            covariance: covariance.clone(),
            exposures: vec![ExposureVector {
                delta_cents: vec![10_000_000_000_000; 3],
                gamma_cents: vec![0; 3],
            }],
            paths: 1,
            horizon_days: 252,
            seed,
            bucket_count: 1,
        })?;
        let mut state = seed;
        let mut expected = Vec::new();
        for _ in 0..2 {
            let uniform = (top_bits(splitmix(&mut state))? + 1.0) / two_pow_53;
            let angle = TAU * top_bits(splitmix(&mut state))? / two_pow_53;
            let radius = (-2.0 * uniform.ln()).sqrt();
            expected.extend([radius * angle.cos(), radius * angle.sin()]);
        }
        let found = simulate_var(&input)?.summary.sensitivities;
        for (factor, normal) in found.iter().zip(expected) {
            let error = real(factor.var_99_contribution_cents)? + normal * 1e13;
            assert!(error.abs() < 2.0, "seed {seed}: off by {error}");
        }
    }
    Ok(())
}

/// Every loss of a question small enough to give each path its own bucket.
fn each_loss(answer: &VarResult) -> Vec<i64> {
    answer.slices.iter().map(|s| s.max_loss_cents).collect()
}

#[test]
fn risk_figures_are_the_order_statistics_of_the_losses() -> Outcome {
    let answer = simulate_var(&VarInput::new(three_factor_spec(250, 250)?)?)?;
    let losses = each_loss(&answer);
    assert!(losses.is_sorted());
    let risk = &answer.summary;
    // 95% of 250 is 237.5, so rank 238. 99% is 247.5, so rank 248, half of
    // which lies in the worst 2.5 paths.
    assert_eq!(losses.get(237), Some(&risk.var_95_cents));
    let [at_99, second, worst] = *losses.last_chunk().ok_or("no tail")?;
    assert_eq!(risk.var_99_cents, at_99);
    let shortfall = (0.5 * real(at_99)? + real(second)? + real(worst)?) / 2.5;
    assert!((real(risk.es_99_cents)? - shortfall).abs() <= 0.5);
    let total: i64 = losses.iter().sum();
    assert_eq!(risk.total_loss_cents, i128::from(total));
    assert!((real(risk.mean_pnl_cents)? + real(total)? / 250.0).abs() <= 0.5);
    Ok(())
}

#[test]
fn factor_contributions_add_up_to_the_risk() -> Outcome {
    let risk = simulate_var(&VarInput::new(three_factor_spec(5_000, 50)?)?)?.summary;
    let factors = &risk.sensitivities;
    let var: i64 = factors.iter().map(|f| f.var_99_contribution_cents).sum();
    assert_eq!(var, risk.var_99_cents);
    let shortfall: i64 = factors.iter().map(|f| f.es_99_contribution_cents).sum();
    // Three contributions and their total, each rounded by up to half a cent.
    assert!((shortfall - risk.es_99_cents).abs() <= 2);
    let net: Vec<_> = factors
        .iter()
        .map(|f| (f.delta_cents, f.gamma_cents))
        .collect();
    let expected = [
        (150_000_000, -300_000_000),
        (-70_000_000, 80_000_000),
        (40_000_000, 50_000_000),
    ];
    assert_eq!(net, expected);
    Ok(())
}

#[test]
fn marginal_var_predicts_a_small_change_in_delta() -> Outcome {
    let bump = 10_000;
    let base = three_factor_spec(1_000, 1)?;
    let before = simulate_var(&VarInput::new(base.clone())?)?.summary;
    for (factor, sensitivity) in before.sensitivities.iter().enumerate() {
        let mut bumped = base.clone();
        let mut delta_cents = vec![0; 3];
        *delta_cents.get_mut(factor).ok_or("no such factor")? = bump;
        bumped.exposures.push(ExposureVector {
            delta_cents,
            gamma_cents: vec![0; 3],
        });
        let after = simulate_var(&VarInput::new(bumped)?)?.summary;
        let moved = real(after.var_99_cents - before.var_99_cents)?;
        let predicted = real(sensitivity.marginal_var_99_micros * bump)? / 1e6;
        assert!(predicted.abs() > 20.0, "the bump is too small to see");
        assert!((moved - predicted).abs() <= 2.0, "{moved} not {predicted}");
    }
    Ok(())
}

#[test]
fn slices_cut_the_paths_into_nearly_equal_shares() -> Outcome {
    let answer = simulate_var(&VarInput::new(three_factor_spec(1_000, MAX_BUCKETS)?)?)?;
    let keys = answer
        .slices
        .iter()
        .map(|s| (s.horizon_days, s.quantile_bucket));
    assert!(keys.eq((0..340).map(|bucket| (10, bucket))));
    let counts = || answer.slices.iter().map(|s| s.path_count);
    assert_eq!(counts().sum::<u32>(), 1_000);
    assert!(counts().all(|count| count == 2 || count == 3));
    Ok(())
}

/// The answer is a contract between machines: workers on any platform must
/// produce these bits. The simulation avoids the platform's `ln`, `sin` and
/// `cos` for this reason.
#[test]
fn an_answer_has_the_same_bits_on_every_machine() -> Outcome {
    let answer = simulate_var(&VarInput::new(three_factor_spec(20_000, 4)?)?)?;
    let digests: Vec<u64> = answer.slices.iter().map(|s| s.digest).collect();
    // Computed by a separate implementation of the same definition.
    let expected = [
        5_733_856_844_389_472_469,
        738_919_677_391_413_599,
        1_147_306_520_820_517_337,
        5_459_357_694_316_234_466,
    ];
    assert_eq!(digests, expected);
    Ok(())
}

#[test]
fn questions_out_of_bounds_are_refused() -> Outcome {
    let refusal = |edit: fn(&mut VarSpec)| -> Result<Option<MathError>, Box<dyn Error>> {
        let mut spec = three_factor_spec(1_000, 10)?;
        edit(&mut spec);
        Ok(VarInput::new(spec).err())
    };
    assert_eq!(refusal(|_| ())?, None);
    assert_eq!(
        refusal(|spec| spec.paths = 0)?,
        Some(MathError::PathCount { found: 0 })
    );
    assert_eq!(
        refusal(|spec| spec.paths = MAX_PATHS + 1)?,
        Some(MathError::PathCount { found: 200_001 })
    );
    assert_eq!(
        refusal(|spec| spec.horizon_days = 0)?,
        Some(MathError::EmptyHorizon)
    );
    assert_eq!(
        refusal(|spec| spec.bucket_count = 0)?,
        Some(MathError::BucketCount { found: 0 })
    );
    assert_eq!(
        refusal(|spec| spec.bucket_count = MAX_BUCKETS + 1)?,
        Some(MathError::BucketCount { found: 341 })
    );
    // A bucket without a path would have no smallest loss.
    assert_eq!(
        refusal(|spec| (spec.paths, spec.bucket_count) = (9, 10))?,
        Some(MathError::BucketCount { found: 10 })
    );
    assert_eq!(
        refusal(|spec| spec.exposures.push(ExposureVector {
            delta_cents: vec![0; 3],
            gamma_cents: vec![0; 2],
        }))?,
        Some(MathError::DimensionMismatch {
            expected: 3,
            found: 2
        })
    );
    assert_eq!(
        refusal(|spec| spec.exposures.push(ExposureVector {
            delta_cents: vec![i64::MAX, 0, 0],
            gamma_cents: vec![0; 3],
        }))?,
        Some(MathError::Overflow)
    );
    Ok(())
}

#[test]
fn losses_that_do_not_fit_are_refused() -> Outcome {
    // Some move in a thousand passes one, taking a full i64 with it.
    let huge = one_factor(1.0, i64::MAX, 0, 1_000, 42)?;
    assert_eq!(simulate_var(&huge).err(), Some(MathError::Overflow));
    let infinite = one_factor(1e150, 0, i64::MAX, 1_000, 42)?;
    assert_eq!(simulate_var(&infinite).err(), Some(MathError::NonFinite));
    Ok(())
}

#[test]
fn an_empty_portfolio_risks_nothing() -> Outcome {
    let input = VarInput::new(VarSpec {
        covariance: three_factors()?,
        exposures: Vec::new(),
        ..three_factor_spec(100, 10)?
    })?;
    let risk = simulate_var(&input)?.summary;
    assert_eq!((risk.es_99_cents, risk.mean_pnl_cents), (0, 0));
    Ok(())
}

/// Independent reference for the external worker fixture. Draw the stream
/// sequentially with libm and price the two correlated deltas directly.
/// All rounded losses and their sums in these small books are exact in f64.
pub(super) fn reference_losses(
    net: i64,
    paths: usize,
    risk: &fund_workbench::VarSummary,
) -> Result<Vec<f64>, Box<dyn Error>> {
    let mut state = 7;
    let mut losses = Vec::with_capacity(paths);
    let scale = (10.0_f64 / 252.0).sqrt();
    let equity = -real(net)? * 0.2 * scale;
    let fx = 50_000.0 * 0.1 * scale;
    for _ in 0..paths {
        let uniform = (top_bits(splitmix(&mut state))? + 1.) / 2_f64.powi(53);
        let angle = TAU * top_bits(splitmix(&mut state))? / 2_f64.powi(53);
        let radius = (-2. * uniform.ln()).sqrt();
        let x = radius * angle.cos();
        let y = radius * angle.sin();
        losses.push(
            (equity * x).round_ties_even() + (fx * (x + 3_f64.sqrt() * y) / 2.).round_ties_even(),
        );
        // The standard stream reserves 32 draws per path.
        for _ in 2..32 {
            splitmix(&mut state);
        }
    }
    losses.sort_by(f64::total_cmp);
    assert_eq!(
        real(risk.var_95_cents)?,
        *losses.get(paths * 95 / 100 - 1).ok_or("95th percentile")?
    );
    assert_eq!(
        real(risk.var_99_cents)?,
        *losses.get(paths * 99 / 100 - 1).ok_or("99th percentile")?
    );
    let tail = losses.get(paths * 99 / 100..).ok_or("tail")?;
    let mean = |values: &[f64]| -> Result<f64, Box<dyn Error>> {
        Ok(
            (values.iter().sum::<f64>() / f64::from(u32::try_from(values.len())?))
                .round_ties_even(),
        )
    };
    assert_eq!(real(risk.es_99_cents)?, mean(tail)?);
    assert_eq!(real(risk.mean_pnl_cents)?, -mean(&losses)?);
    assert_eq!(
        real(i64::try_from(risk.total_loss_cents)?)?,
        losses.iter().sum::<f64>()
    );
    Ok(losses)
}
