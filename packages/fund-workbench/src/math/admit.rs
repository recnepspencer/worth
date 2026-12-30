//! The check a finished answer passes before anyone relies on it.
use std::fmt;

use super::error::MathError;
use super::monte_carlo::{boundary_weight, quantile_rank, VarInput, VarSummary};
use super::number::div_half_even;
use super::slices::{bucket_paths, VarScenarioSlice};

/// Why an answer was not admitted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdmissionError<E> {
    /// The answer is wrong.
    Refused(MathError),
    /// The caller's meter stopped the check. The answer is undecided.
    Stopped(E),
}

impl<E> From<MathError> for AdmissionError<E> {
    fn from(error: MathError) -> Self {
        Self::Refused(error)
    }
}

impl<E: fmt::Display> fmt::Display for AdmissionError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(error) => write!(f, "the answer was refused: {error}"),
            Self::Stopped(stop) => write!(f, "the check was stopped: {stop}"),
        }
    }
}

impl<E: std::error::Error> std::error::Error for AdmissionError<E> {}

/// Check an answer against its question without simulating it again.
///
/// The slices must be the question's own, complete, in order and internally
/// consistent, and must add up to the summary's total. The summary's risk
/// figures must then be ones those slices allow: each VaR inside the bucket
/// holding its rank, and the shortfall a possible mean of the tail. Every
/// figure is an integer, so none can be NaN or infinite.
///
/// This cannot tell whether the losses came from the question's seed; only
/// simulating again can. The marginal slope is informational. Even
/// a valid loss at zero exposure leaves its driving move unknown.
///
/// `charge` is called with one unit before each factor and each slice is
/// read, and its first error ends the check.
pub fn verify_var_result<E>(
    input: &VarInput,
    summary: &VarSummary,
    slices: &[VarScenarioSlice],
    charge: &mut impl FnMut(u64) -> Result<(), E>,
) -> Result<(), AdmissionError<E>> {
    let mut meter = || charge(1).map_err(AdmissionError::Stopped);
    if summary.question != input.question {
        return Err(MathError::WrongQuestion.into());
    }
    let ordered = 0 <= summary.var_95_cents
        && summary.var_95_cents <= summary.var_99_cents
        && summary.var_99_cents <= summary.es_99_cents;
    if !ordered {
        return Err(MathError::RiskOrder.into());
    }
    let boundary_loss = check_sensitivities(input, summary, &mut meter)?;
    let ladder = check_slices(input, slices, &mut meter)?;
    check_figures(input, summary, boundary_loss, &ladder)?;
    Ok(())
}

/// The factors must restate the question's exposures and add up to the risk.
/// Returns the loss at the 99% rank, before the VaR's floor at zero.
fn check_sensitivities<E>(
    input: &VarInput,
    summary: &VarSummary,
    meter: &mut impl FnMut() -> Result<(), AdmissionError<E>>,
) -> Result<i128, AdmissionError<E>> {
    if summary.sensitivities.len() != input.net.len() {
        return Err(MathError::Sensitivities.into());
    }
    let mut boundary_loss = 0_i128;
    let mut shortfall = 0_i128;
    let mut factors = 0_i128;
    for ((factor, exposure), found) in (0_u32..).zip(&input.net).zip(&summary.sensitivities) {
        meter()?;
        let restated = found.factor == factor
            && found.delta_cents == exposure.delta_cents
            && found.gamma_cents == exposure.gamma_cents;
        if !restated {
            return Err(MathError::Sensitivities.into());
        }
        boundary_loss += i128::from(found.var_99_contribution_cents);
        shortfall += i128::from(found.es_99_contribution_cents);
        factors += 1;
    }
    // Each contribution to the shortfall, and the shortfall itself, was
    // rounded by at most half a cent.
    let rounding = 2 * (shortfall.max(0) - i128::from(summary.es_99_cents)).abs();
    if boundary_loss.max(0) != i128::from(summary.var_99_cents) || rounding > factors + 1 {
        return Err(MathError::Sensitivities.into());
    }
    Ok(boundary_loss)
}

/// What the slices, once each is checked, say about the distribution.
struct Ladder {
    total_loss: i128,
    at_95: Option<Rung>,
    at_99: Option<Rung>,
}

/// The bucket holding a rank.
#[derive(Clone, Copy)]
struct Rung {
    min_loss: i128,
    max_loss: i128,
    /// Paths ranked past the one sought but still in this bucket.
    paths_after: u32,
    paths_before: u32,
    bucket_total: i128,
    /// The total loss up to the end of this bucket.
    total_through: i128,
}

fn check_slices<E>(
    input: &VarInput,
    slices: &[VarScenarioSlice],
    meter: &mut impl FnMut() -> Result<(), AdmissionError<E>>,
) -> Result<Ladder, AdmissionError<E>> {
    if u32::try_from(slices.len()) != Ok(input.bucket_count) {
        return Err(MathError::SliceCount {
            expected: input.bucket_count,
            found: slices.len(),
        }
        .into());
    }
    let rank_95 = quantile_rank(95, input.paths);
    let rank_99 = quantile_rank(99, input.paths);
    let mut ladder = Ladder {
        total_loss: 0,
        at_95: None,
        at_99: None,
    };
    let mut last_rank = 0;
    let mut floor = i64::MIN;
    for (bucket, slice) in (0..input.bucket_count).zip(slices) {
        meter()?;
        check_slice(input, bucket, slice)?;
        if slice.min_loss_cents < floor {
            return Err(MathError::BucketOrder { bucket }.into());
        }
        floor = slice.max_loss_cents;
        // Each count is its bucket's exact share, so they add up to the paths.
        last_rank += slice.path_count;
        ladder.total_loss += slice.total_loss_cents;
        let rung = |rank: u32| Rung {
            min_loss: i128::from(slice.min_loss_cents),
            max_loss: i128::from(slice.max_loss_cents),
            paths_after: last_rank - rank,
            paths_before: slice.path_count - 1 - (last_rank - rank),
            bucket_total: slice.total_loss_cents,
            total_through: ladder.total_loss,
        };
        if ladder.at_95.is_none() && last_rank >= rank_95 {
            ladder.at_95 = Some(rung(rank_95));
        }
        if ladder.at_99.is_none() && last_rank >= rank_99 {
            ladder.at_99 = Some(rung(rank_99));
        }
    }
    Ok(ladder)
}

/// One slice on its own: its key, digest, share of the paths, and figures
/// that some set of losses could have.
fn check_slice(input: &VarInput, bucket: u32, slice: &VarScenarioSlice) -> Result<(), MathError> {
    if slice.horizon_days != input.horizon_days || slice.quantile_bucket != bucket {
        return Err(MathError::SliceKey {
            expected: bucket,
            found: slice.quantile_bucket,
        });
    }
    if slice.question != input.question {
        return Err(MathError::WrongQuestion);
    }
    slice.check_digest()?;
    if slice.path_count != bucket_paths(input.paths, input.bucket_count, bucket) {
        return Err(MathError::BucketPaths { bucket });
    }
    // One path sits at each bound; the rest lie anywhere between.
    let min = i128::from(slice.min_loss_cents);
    let max = i128::from(slice.max_loss_cents);
    let count = i128::from(slice.path_count);
    let least = min * (count - 1) + max;
    let most = max * (count - 1) + min;
    let possible = min <= max && (least..=most).contains(&slice.total_loss_cents);
    // Tested first, the total is small enough for the mean to be exact.
    if !possible
        || div_half_even(slice.total_loss_cents, count)? != i128::from(slice.mean_loss_cents)
    {
        return Err(MathError::BucketLosses { bucket });
    }
    Ok(())
}

/// The summary's figures against the distribution the slices describe.
fn check_figures(
    input: &VarInput,
    summary: &VarSummary,
    boundary_loss: i128,
    ladder: &Ladder,
) -> Result<(), MathError> {
    let paths = i128::from(input.paths);
    if ladder.total_loss != summary.total_loss_cents {
        return Err(MathError::TotalLoss);
    }
    if div_half_even(-ladder.total_loss, paths)? != i128::from(summary.mean_pnl_cents) {
        return Err(MathError::MeanPnl);
    }
    // Every rank is in some bucket, since the buckets hold every path.
    let (Some(at_95), Some(at_99)) = (ladder.at_95, ladder.at_99) else {
        return Err(MathError::VarOutsideBucket);
    };
    let var_95 = i128::from(summary.var_95_cents);
    let inside_95 = (at_95.min_loss.max(0)..=at_95.max_loss.max(0)).contains(&var_95);
    if !inside_95 || !(at_99.min_loss..=at_99.max_loss).contains(&boundary_loss) {
        return Err(MathError::VarOutsideBucket);
    }
    // The tail is the boundary loss at its weight, the paths after it in its
    // bucket (each between the boundary loss and the bucket's largest) and
    // every later bucket, whose totals are exact.
    let later_buckets = ladder.total_loss - at_99.total_through;
    // Reserve the observed extrema and intersect both sides of the
    // boundary with the bucket total. With no path on a side the
    // boundary itself must be that extremum.
    let before = i128::from(at_99.paths_before);
    let after = i128::from(at_99.paths_after);
    if (before == 0 && boundary_loss != at_99.min_loss)
        || (after == 0 && boundary_loss != at_99.max_loss)
    {
        return Err(MathError::VarOutsideBucket);
    }
    let rest = at_99.bucket_total - boundary_loss;
    let least = ((after - 1) * boundary_loss + at_99.max_loss)
        .max(rest - (before - 1) * boundary_loss - at_99.min_loss);
    let most = (after * at_99.max_loss).min(rest - before * at_99.min_loss);
    let shortfall = |loss_after: i128| {
        let past = loss_after + later_buckets;
        let weighted = i128::from(boundary_weight(input.paths)) * boundary_loss + 100 * past;
        Ok(div_half_even(weighted, paths)?.max(0))
    };
    let possible = shortfall(least)?..=shortfall(most)?;
    if least > most || !possible.contains(&i128::from(summary.es_99_cents)) {
        return Err(MathError::ShortfallOutsideTail);
    }
    Ok(())
}
