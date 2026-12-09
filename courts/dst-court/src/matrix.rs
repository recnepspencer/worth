//! The seed matrix every simulator runs under, and one-seed replay.
//!
//! By default a simulator runs a fixed, named matrix of seeds derived from
//! its own name, so CI is deterministic. `WORTH_DST_SEED=<u64>` (decimal or
//! `0x` hex) replays exactly one seed; `WORTH_DST_SEEDS=<n>` and
//! `WORTH_DST_STEPS=<n>` widen the matrix for a soak run. A failing seed
//! panics with the seed, the step, the replay command and the full
//! operation log.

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
    pub seeds: usize,
    pub steps: usize,
}

impl Matrix {
    /// `name` must equal the test's name, so the printed replay command
    /// selects it.
    pub const fn new(name: &'static str, seeds: usize, steps: usize) -> Self {
        Self { name, seeds, steps }
    }

    /// The seeds this run covers: the replay seed alone, or the matrix.
    pub fn seeds(&self) -> Vec<u64> {
        if let Some(seed) = env_u64("WORTH_DST_SEED") {
            return vec![seed];
        }
        let count = env_u64("WORTH_DST_SEEDS").map_or(self.seeds, |n| n as usize);
        let mut mix = SplitMix64::new(name_word(self.name));
        (0..count).map(|_| mix.next_u64()).collect()
    }

    /// Randomized steps per seed.
    pub fn steps(&self) -> usize {
        env_u64("WORTH_DST_STEPS").map_or(self.steps, |n| n as usize)
    }

    /// Runs `simulate(seed, steps, trace)` for every seed. The simulator
    /// asserts its invariants as it goes; the first failing seed aborts the
    /// run with a replayable report.
    pub fn run(&self, simulate: impl Fn(u64, usize, &mut Trace)) -> Executed {
        let seeds = self.seeds();
        let steps = self.steps();
        for &seed in &seeds {
            let mut trace = Trace::default();
            let outcome =
                panic::catch_unwind(AssertUnwindSafe(|| simulate(seed, steps, &mut trace)));
            if let Err(payload) = outcome {
                let message = payload
                    .downcast_ref::<String>()
                    .map(String::as_str)
                    .or_else(|| payload.downcast_ref::<&str>().copied())
                    .unwrap_or("non-string panic payload");
                panic!(
                    "\nDST FAILURE in `{name}`\n  seed: {seed}\n  step: {step}\n  cause: {message}\n  \
                     replay: WORTH_DST_SEED={seed} cargo test --release -p dst-court {name}\n\
                     operation log ({ops} entries):\n{trace}",
                    name = self.name,
                    step = trace.step(),
                    ops = trace.len(),
                );
            }
        }
        let executed = Executed {
            seeds: seeds.len(),
            steps: seeds.len() * steps,
        };
        eprintln!(
            "dst {}: {} seeds x {} steps = {} steps",
            self.name, executed.seeds, steps, executed.steps
        );
        executed
    }
}

fn env_u64(key: &str) -> Option<u64> {
    let raw = std::env::var(key).ok()?;
    let raw = raw.trim();
    let parsed = match raw.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16),
        None => raw.parse(),
    };
    Some(parsed.unwrap_or_else(|_| panic!("{key}={raw} is not a u64")))
}

/// FNV-1a of the simulator name: each simulator draws its own seeds.
fn name_word(name: &str) -> u64 {
    name.bytes().fold(0xCBF2_9CE4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3)
    })
}
