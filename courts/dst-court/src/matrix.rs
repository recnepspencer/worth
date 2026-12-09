//! The seed matrix every simulator runs under, and one-seed replay.
//!
//! By default a simulator runs a fixed, named matrix of seeds derived from
//! its own name, so CI is deterministic. `WORTH_DST_SEED=<u64>` (decimal or
//! `0x` hex) replays exactly one seed; `WORTH_DST_SEEDS=<n>` and
//! `WORTH_DST_STEPS=<n>` widen the matrix for a soak run. A failing seed
//! stops the run with a [`MatrixFailure`] naming the seed, the step, the
//! replay command and the full operation log.

use std::fmt::{self, Display};
use std::panic::{self, AssertUnwindSafe};

use crate::rng::SplitMix64;
use crate::trace::Trace;

/// The shape of one simulator's run: its name, how many seeds and how many
/// randomized steps per seed.
#[derive(Clone, Copy, Debug)]
pub struct Matrix {
    name: &'static str,
    seeds: usize,
    steps: usize,
}

/// What one matrix run executed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Executed {
    pub name: &'static str,
    pub seeds: usize,
    pub steps_per_seed: usize,
    pub steps: usize,
}

/// Why a matrix run stopped before covering every seed.
#[derive(Debug)]
pub enum MatrixFailure {
    /// A `WORTH_DST_*` override is not a count this platform can run.
    Override { key: &'static str, raw: String },
    /// A seed broke an invariant: the replayable report.
    Seed {
        name: &'static str,
        seed: u64,
        cause: String,
        trace: Trace,
    },
}

impl Matrix {
    /// `name` must equal the test's name, so the printed replay command
    /// selects it.
    pub const fn new(name: &'static str, seeds: usize, steps: usize) -> Self {
        Self { name, seeds, steps }
    }

    /// The seeds this run covers: the replay seed alone, or the matrix.
    pub fn seeds(&self) -> Result<Vec<u64>, MatrixFailure> {
        if let Some(seed) = env_u64("WORTH_DST_SEED")? {
            return Ok(vec![seed]);
        }
        let count = env_count("WORTH_DST_SEEDS")?.unwrap_or(self.seeds);
        let mut mix = SplitMix64::new(name_word(self.name));
        Ok((0..count).map(|_| mix.next_u64()).collect())
    }

    /// Randomized steps per seed.
    pub fn steps(&self) -> Result<usize, MatrixFailure> {
        Ok(env_count("WORTH_DST_STEPS")?.unwrap_or(self.steps))
    }

    /// Runs `simulate(seed, steps, trace)` for every seed. The simulator
    /// asserts its invariants as it goes; the first failing seed stops the
    /// run with a replayable report.
    pub fn run(
        &self,
        simulate: impl Fn(u64, usize, &mut Trace),
    ) -> Result<Executed, MatrixFailure> {
        let seeds = self.seeds()?;
        let steps = self.steps()?;
        for &seed in &seeds {
            let mut trace = Trace::default();
            let outcome =
                panic::catch_unwind(AssertUnwindSafe(|| simulate(seed, steps, &mut trace)));
            if let Err(payload) = outcome {
                let cause = payload
                    .downcast_ref::<String>()
                    .map(String::as_str)
                    .or_else(|| payload.downcast_ref::<&str>().copied())
                    .unwrap_or("non-string panic payload")
                    .to_owned();
                return Err(MatrixFailure::Seed {
                    name: self.name,
                    seed,
                    cause,
                    trace,
                });
            }
        }
        Ok(Executed {
            name: self.name,
            seeds: seeds.len(),
            steps_per_seed: steps,
            steps: seeds.len() * steps,
        })
    }
}

impl Display for Executed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "dst {}: {} seeds x {} steps = {} steps",
            self.name, self.seeds, self.steps_per_seed, self.steps
        )
    }
}

impl Display for MatrixFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Override { key, raw } => write!(f, "{key}={raw} is not a u64"),
            Self::Seed {
                name,
                seed,
                cause,
                trace,
            } => write!(
                f,
                "\nDST FAILURE in `{name}`\n  seed: {seed}\n  step: {step}\n  cause: {cause}\n  \
                 replay: WORTH_DST_SEED={seed} cargo test --release -p dst-court {name}\n\
                 operation log ({ops} entries):\n{trace}",
                step = trace.step(),
                ops = trace.len(),
            ),
        }
    }
}

/// The `u64` override in `key`, when set.
fn env_u64(key: &'static str) -> Result<Option<u64>, MatrixFailure> {
    let Ok(raw) = std::env::var(key) else {
        return Ok(None);
    };
    let raw = raw.trim();
    let parsed = match raw.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16),
        None => raw.parse(),
    };
    parsed.map(Some).map_err(|_| MatrixFailure::Override {
        key,
        raw: raw.to_owned(),
    })
}

/// The count override in `key`, when set.
fn env_count(key: &'static str) -> Result<Option<usize>, MatrixFailure> {
    env_u64(key)?
        .map(|count| {
            usize::try_from(count).map_err(|_| MatrixFailure::Override {
                key,
                raw: count.to_string(),
            })
        })
        .transpose()
}

/// FNV-1a of the simulator name: each simulator draws its own seeds.
fn name_word(name: &str) -> u64 {
    name.bytes().fold(0xCBF2_9CE4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3)
    })
}
