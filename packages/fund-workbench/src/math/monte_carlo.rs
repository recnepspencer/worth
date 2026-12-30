//! Correlated multi-factor Monte Carlo: value at risk, expected shortfall
//! and what each factor contributed to them.
use super::admit::AdmissionError;
use super::cholesky::CovarianceMatrix;
use super::digest::Fnv1a;
use super::error::MathError;
use super::gaussian::NormalStream;
use super::number::{div_half_even, f64_from_i64, round_to_i64, to_i64};
use super::slices::{cut_slices, VarScenarioSlice, MAX_BUCKETS};

/// The most scenarios one question may simulate.
pub const MAX_PATHS: u32 = 200_000;

const TRADING_DAYS_PER_YEAR: f64 = 252.0;
const MICROS: f64 = 1e6;

/// One book's exposure to every factor. A relative move `x` in a factor
/// (`0.01` is 1%) changes the book's value by `delta * x + gamma * x^2 / 2`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExposureVector {
    pub delta_cents: Vec<i64>,
    pub gamma_cents: Vec<i64>,
}

/// A question as asked.
#[derive(Clone, Debug)]
pub struct VarSpec {
    pub covariance: CovarianceMatrix,
    /// The portfolio is the sum of these books.
    pub exposures: Vec<ExposureVector>,
    pub paths: u32,
    /// Trading days, 252 to the year.
    pub horizon_days: u32,
    pub seed: u64,
    /// How many slices the loss distribution is cut into.
    pub bucket_count: u32,
}

/// A question that can be simulated: every bound is checked and the books
/// are netted.
#[derive(Clone, Debug)]
pub struct VarInput {
    covariance: CovarianceMatrix,
    pub(super) net: Vec<NetExposure>,
    pub(super) paths: u32,
    pub(super) horizon_days: u32,
    seed: u64,
    pub(super) bucket_count: u32,
    pub(super) question: u64,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct NetExposure {
    pub(super) delta_cents: i64,
    pub(super) gamma_cents: i64,
}

/// What one factor did to the portfolio's risk.
#[derive(Clone, Copy, Debug, Eq, PartialEq, worth_query_decl::WorthBinaryValue)]
#[worth(namespace = "fund.factorsensitivity")]
pub struct FactorSensitivity {
    /// The factor's row in the covariance matrix.
    pub factor: u32,
    pub delta_cents: i64,
    pub gamma_cents: i64,
    /// Negated relative move at the 99% rank, rounded to millionths.
    /// Local slope before flooring, holding the selected path fixed.
    /// Informational only. Admission cannot verify the move from rounded
    /// losses (a zero exposure, for instance, admits every move).
    pub marginal_var_99_micros: i64,
    /// The factor's loss in the scenario that sets the 99% VaR. The factors'
    /// contributions add up to that scenario's loss exactly. One scenario is
    /// a noisy attribution; for a stable one use `es_99_contribution_cents`.
    pub var_99_contribution_cents: i64,
    /// The factor's mean loss over the tail behind the expected shortfall,
    /// to the nearest cent.
    pub es_99_contribution_cents: i64,
}

/// The portfolio's risk over the horizon. Losses are positive. A VaR or
/// shortfall is never below zero: a portfolio that gains even in its tail
/// has none at risk.
#[derive(Clone, Debug, Eq, PartialEq, worth_query_decl::WorthBinaryValue)]
#[worth(namespace = "fund.varsummary")]
pub struct VarSummary {
    /// The digest of the question this answers.
    pub question: u64,
    pub var_95_cents: i64,
    pub var_99_cents: i64,
    pub es_99_cents: i64,
    pub mean_pnl_cents: i64,
    pub total_loss_cents: i128,
    /// One per factor, in factor order.
    pub sensitivities: Vec<FactorSensitivity>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VarResult {
    pub summary: VarSummary,
    /// One per bucket, in bucket order.
    pub slices: Vec<VarScenarioSlice>,
}

impl VarInput {
    pub fn new(spec: VarSpec) -> Result<Self, MathError> {
        if !(1..=MAX_PATHS).contains(&spec.paths) {
            return Err(MathError::PathCount { found: spec.paths });
        }
        if spec.horizon_days == 0 {
            return Err(MathError::EmptyHorizon);
        }
        // Every bucket holds a path, so each has a smallest and largest loss.
        if !(1..=MAX_BUCKETS.min(spec.paths)).contains(&spec.bucket_count) {
            return Err(MathError::BucketCount {
                found: spec.bucket_count,
            });
        }
        let net = net_exposures(&spec.exposures, spec.covariance.factor_count())?;
        let question = question_digest(&spec, &net);
        Ok(Self {
            covariance: spec.covariance,
            net,
            paths: spec.paths,
            horizon_days: spec.horizon_days,
            seed: spec.seed,
            bucket_count: spec.bucket_count,
            question,
        })
    }
}

fn net_exposures(
    exposures: &[ExposureVector],
    factors: usize,
) -> Result<Vec<NetExposure>, MathError> {
    let mut net = vec![NetExposure::default(); factors];
    for book in exposures {
        for found in [book.delta_cents.len(), book.gamma_cents.len()] {
            if found != factors {
                return Err(MathError::DimensionMismatch {
                    expected: factors,
                    found,
                });
            }
        }
        let greeks = book.delta_cents.iter().zip(&book.gamma_cents);
        for (sum, (delta, gamma)) in net.iter_mut().zip(greeks) {
            sum.delta_cents = checked_sum(sum.delta_cents, *delta)?;
            sum.gamma_cents = checked_sum(sum.gamma_cents, *gamma)?;
        }
    }
    Ok(net)
}

fn checked_sum(a: i64, b: i64) -> Result<i64, MathError> {
    a.checked_add(b).ok_or(MathError::Overflow)
}

/// Covers everything the answer depends on. The factor count fixes how many
/// words follow it, so no two questions share an encoding.
fn question_digest(spec: &VarSpec, net: &[NetExposure]) -> u64 {
    let mut digest = Fnv1a::new(b"fund-workbench.var-question.1")
        .bytes(&spec.paths.to_le_bytes())
        .bytes(&spec.horizon_days.to_le_bytes())
        .bytes(&spec.bucket_count.to_le_bytes())
        .bytes(&spec.seed.to_le_bytes());
    for exposure in net {
        digest = digest
            .bytes(&exposure.delta_cents.to_le_bytes())
            .bytes(&exposure.gamma_cents.to_le_bytes());
    }
    for entry in spec.covariance.entries() {
        digest = digest.bytes(&entry.to_bits().to_le_bytes());
    }
    digest.finish()
}

/// The smallest rank, counting from one, that at least `percent` of `paths`
/// sorted losses reach.
pub(super) fn quantile_rank(percent: u32, paths: u32) -> u32 {
    (percent * paths).div_ceil(100)
}

/// The weight, in hundredths of a path, that the loss at the 99% rank has in
/// the worst 1%. Every loss past it weighs 100 and all of them `paths`.
pub(super) fn boundary_weight(paths: u32) -> u32 {
    100 * quantile_rank(99, paths) - 99 * paths
}

/// Simulate the question. Each factor's loss in each scenario is rounded to
/// a cent, and everything after that is exact integer arithmetic.
pub fn simulate_var(input: &VarInput) -> Result<VarResult, MathError> {
    match compute_monte_carlo_var(input, |_| Ok::<_, std::convert::Infallible>(())) {
        Ok(answer) => Ok(answer),
        Err(AdmissionError::Refused(error)) => Err(error),
        Err(AdmissionError::Stopped(never)) => match never {},
    }
}

/// Run the simulation cooperatively. Charge one unit per path, including
/// each replay for attribution, and check for cancellation before sorting.
pub fn compute_monte_carlo_var<E>(
    input: &VarInput,
    mut charge: impl FnMut(u64) -> Result<(), E>,
) -> Result<VarResult, AdmissionError<E>> {
    let mut simulator = Simulator::new(input);
    let mut ranked = Vec::new();
    for path in 0..input.paths {
        charge(1).map_err(AdmissionError::Stopped)?;
        ranked.push((simulator.loss(path)?, path));
    }
    // Equal losses rank by path, so the order is total.
    charge(0).map_err(AdmissionError::Stopped)?;
    ranked.sort_unstable();

    let tail = Tail::collect(&mut simulator, &ranked, &mut charge)?;
    let total_loss_cents: i128 = ranked.iter().map(|(loss, _)| i128::from(*loss)).sum();
    let paths = i128::from(input.paths);
    let summary = VarSummary {
        question: input.question,
        var_95_cents: tail.loss_95.max(0),
        var_99_cents: tail.loss_99.max(0),
        es_99_cents: to_i64(div_half_even(tail.weighted_loss(), paths)?)?.max(0),
        mean_pnl_cents: to_i64(div_half_even(-total_loss_cents, paths)?)?,
        total_loss_cents,
        sensitivities: tail.sensitivities(input)?,
    };
    let slices = cut_slices(
        input.question,
        input.horizon_days,
        input.paths,
        input.bucket_count,
        ranked.iter().map(|(loss, _)| *loss),
    )?;
    Ok(VarResult { summary, slices })
}

/// Replays any scenario of a question on its own.
struct Simulator<'a> {
    input: &'a VarInput,
    stream: NormalStream,
    horizon_scale: f64,
    normals: Vec<f64>,
}

struct FactorOutcome {
    relative_move: f64,
    loss_cents: i64,
}

impl<'a> Simulator<'a> {
    fn new(input: &'a VarInput) -> Self {
        Self {
            input,
            stream: NormalStream::new(input.seed),
            horizon_scale: (f64::from(input.horizon_days) / TRADING_DAYS_PER_YEAR).sqrt(),
            normals: vec![0.0; input.net.len()],
        }
    }

    /// What each factor did in scenario `path`.
    fn outcomes(
        &mut self,
        path: u32,
    ) -> impl Iterator<Item = Result<FactorOutcome, MathError>> + '_ {
        self.stream.fill(path, &mut self.normals);
        let scale = self.horizon_scale;
        let annual_moves = self.input.covariance.correlate(&self.normals);
        annual_moves
            .zip(&self.input.net)
            .map(move |(annual, exposure)| {
                let x = annual * scale;
                let pnl = f64_from_i64(exposure.delta_cents) * x
                    + 0.5 * f64_from_i64(exposure.gamma_cents) * x * x;
                Ok(FactorOutcome {
                    relative_move: x,
                    loss_cents: round_to_i64(-pnl)?,
                })
            })
    }

    fn loss(&mut self, path: u32) -> Result<i64, MathError> {
        let mut total = 0_i128;
        for outcome in self.outcomes(path) {
            total += i128::from(outcome?.loss_cents);
        }
        to_i64(total)
    }
}

/// The quantile losses, and each factor's part in the worst 1%.
struct Tail {
    loss_95: i64,
    loss_99: i64,
    factors: Vec<FactorTail>,
}

#[derive(Clone, Copy, Default)]
struct FactorTail {
    /// At the 99% rank.
    relative_move: f64,
    loss_cents: i64,
    /// Over the whole tail, in hundredths of a cent-path.
    weighted_loss: i128,
}

impl Tail {
    fn collect<E>(
        simulator: &mut Simulator<'_>,
        ranked: &[(i64, u32)],
        charge: &mut impl FnMut(u64) -> Result<(), E>,
    ) -> Result<Self, AdmissionError<E>> {
        let paths = simulator.input.paths;
        let rank_95 = quantile_rank(95, paths);
        let rank_99 = quantile_rank(99, paths);
        let mut tail = Self {
            loss_95: 0,
            loss_99: 0,
            factors: vec![FactorTail::default(); simulator.input.net.len()],
        };
        for (rank, (loss, path)) in (1..=paths).zip(ranked) {
            if rank == rank_95 {
                tail.loss_95 = *loss;
            }
            if rank < rank_99 {
                continue;
            }
            charge(1).map_err(AdmissionError::Stopped)?;
            let at_boundary = rank == rank_99;
            let weight = if at_boundary {
                tail.loss_99 = *loss;
                boundary_weight(paths)
            } else {
                100
            };
            for (factor, outcome) in tail.factors.iter_mut().zip(simulator.outcomes(*path)) {
                let outcome = outcome?;
                factor.weighted_loss += i128::from(weight) * i128::from(outcome.loss_cents);
                if at_boundary {
                    factor.relative_move = outcome.relative_move;
                    factor.loss_cents = outcome.loss_cents;
                }
            }
        }
        Ok(tail)
    }

    fn weighted_loss(&self) -> i128 {
        self.factors.iter().map(|factor| factor.weighted_loss).sum()
    }

    fn sensitivities(&self, input: &VarInput) -> Result<Vec<FactorSensitivity>, MathError> {
        let paths = i128::from(input.paths);
        let explain = |((factor, tail), exposure): ((u32, &FactorTail), &NetExposure)| {
            Ok(FactorSensitivity {
                factor,
                delta_cents: exposure.delta_cents,
                gamma_cents: exposure.gamma_cents,
                marginal_var_99_micros: round_to_i64(-tail.relative_move * MICROS)?,
                var_99_contribution_cents: tail.loss_cents,
                es_99_contribution_cents: to_i64(div_half_even(tail.weighted_loss, paths)?)?,
            })
        };
        let factors = (0..).zip(&self.factors).zip(&input.net);
        factors.map(explain).collect()
    }
}
