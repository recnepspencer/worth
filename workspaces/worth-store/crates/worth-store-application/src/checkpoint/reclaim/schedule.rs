//! One checkpoint's reclamation budget, spent in slices that each fit one
//! short Home journal writer hold.
//!
//! The ceiling is per checkpoint: up to `ROUNDS` rounds, each repacking up to
//! `REPACK_GENERATIONS` sealed generations, copying up to `EVACUATION_MOVES`
//! extents and running up to `PASSES` reclaim passes of `PASS_ARTIFACTS`
//! artifacts and `PASS_BYTES` bytes. Slicing changes only how much of it one
//! hold runs, never how much one checkpoint may retire. A slice that spends
//! its whole budget leaves the phase running, since the Store pass it stands
//! for would have continued; any other end is the end that pass reports.
use super::super::ApplicationHomeReclamationFailure as Failure;
use worth_store::physical_runtime::{
    PhysicalArenaEvacuationPass, PhysicalArenaEvacuationPassEnd as EvacuationEnd,
    PhysicalReclaimBudget, PhysicalReclaimPass, PhysicalReclaimPassEnd as ReclaimEnd,
    PhysicalRetirementDenial as Denial, PhysicalSealedPageRepackPass,
    PhysicalSealedPageRepackPassEnd as RepackEnd,
};

/// Repack-evacuate-reclaim rounds one checkpoint may run.
const ROUNDS: usize = 2;
/// Sealed generations one round may repack.
const REPACK_GENERATIONS: u64 = 16;
/// Extents one round may copy out of a sparse arena.
const EVACUATION_MOVES: u64 = 64;
/// Reclaim passes one round may run.
const PASSES: usize = 4;
/// Artifacts and bytes one reclaim pass may retire.
const PASS_ARTIFACTS: u64 = 64;
const PASS_BYTES: u64 = 64 * 1024 * 1024;
/// Work one writer hold may run. Repacking vacates one generation per slice
/// and completes one trailing maintenance checkpoint once per round when any
/// generation was vacated; an extent move completes a fuzzy Store checkpoint;
/// retiring an artifact reuses its pass's covering checkpoint.
const SLICE_GENERATIONS: u64 = 1;
const SLICE_MOVES: u64 = 1;
const SLICE_ARTIFACTS: u64 = 8;

/// The Store work one writer hold runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Slice {
    Repack { generations: u64 },
    RepackCheckpoint,
    Evacuate { moves: u64 },
    Reclaim(PhysicalReclaimBudget),
}

/// What the Store reported for one slice; `Stopped` once the request
/// stopped (cancelled or past its deadline).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SliceOutcome {
    Repacked(PhysicalSealedPageRepackPass),
    RepackCheckpointed,
    Evacuated(PhysicalArenaEvacuationPass),
    Reclaimed(PhysicalReclaimPass),
    Stopped,
}

/// Where one checkpoint's reclamation stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ReclaimSchedule {
    round: usize,
    phase: Phase,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Repack {
        repacked: u64,
    },
    RepackCheckpoint,
    Evacuate {
        repacked: bool,
        moved: u64,
    },
    /// `progressed`: the round's repack or evacuation left work a further
    /// round can retire.
    Reclaim {
        progressed: bool,
        pass: ReclaimPassProgress,
    },
    Done,
}

/// Which of the round's reclaim passes the next slice continues, and how much
/// of that pass's item quota (retirement or superseded-inline discovery) and
/// byte window have been spent so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ReclaimPassProgress {
    index: usize,
    spent: u64,
    bytes: u64,
}

impl ReclaimSchedule {
    pub(super) const fn new() -> Self {
        Self {
            round: 0,
            phase: Phase::Repack { repacked: 0 },
        }
    }

    pub(super) const fn round(&self) -> usize {
        self.round
    }

    /// The next slice, or `None` once this checkpoint's reclamation ended.
    pub(super) fn next_slice(&self) -> Option<Slice> {
        match self.phase {
            Phase::Repack { repacked } => Some(Slice::Repack {
                generations: repack_slice(repacked),
            }),
            Phase::RepackCheckpoint => Some(Slice::RepackCheckpoint),
            Phase::Evacuate { moved, .. } => Some(Slice::Evacuate {
                moves: evacuation_slice(moved),
            }),
            Phase::Reclaim { pass, .. } => Some(Slice::Reclaim(pass.slice())),
            Phase::Done => None,
        }
    }

    /// Advances past the slice `next_slice` named. A retirement denial no
    /// later checkpoint can clear fails the reclamation.
    pub(super) fn record(&mut self, outcome: SliceOutcome) -> Result<(), Failure> {
        self.phase = match (self.phase, outcome) {
            (_, SliceOutcome::Stopped) => Phase::Done,
            (Phase::Repack { repacked }, SliceOutcome::Repacked(pass)) => {
                after_repack(repacked, pass)
            }
            (Phase::RepackCheckpoint, SliceOutcome::RepackCheckpointed) => Phase::Evacuate {
                repacked: true,
                moved: 0,
            },
            (Phase::Evacuate { repacked, moved }, SliceOutcome::Evacuated(pass)) => {
                after_evacuation(repacked, moved, pass)
            }
            (Phase::Reclaim { progressed, pass }, SliceOutcome::Reclaimed(reclaimed)) => {
                match reclaimed.end {
                    ReclaimEnd::BudgetExhausted => match pass.after_spent(reclaimed) {
                        Some(pass) => Phase::Reclaim { progressed, pass },
                        None => self.after_round(progressed),
                    },
                    ReclaimEnd::Drained
                    | ReclaimEnd::Denied(
                        Denial::Absent
                        | Denial::Protected
                        | Denial::Waiting
                        | Denial::ArenaIndexCapacity,
                    ) => self.after_round(progressed),
                    ReclaimEnd::Denied(denial) => {
                        self.phase = Phase::Done;
                        return Err(Failure::Retirement(denial));
                    }
                }
            }
            (phase, outcome) => unreachable!("{outcome:?} does not answer a {phase:?} slice"),
        };
        Ok(())
    }

    /// A further round runs only when this one repacked or evacuated.
    fn after_round(&mut self, progressed: bool) -> Phase {
        if !progressed || self.round + 1 == ROUNDS {
            return Phase::Done;
        }
        self.round += 1;
        Phase::Repack { repacked: 0 }
    }
}

impl ReclaimPassProgress {
    const FIRST: Self = Self {
        index: 0,
        spent: 0,
        bytes: 0,
    };

    /// What is left of this pass's artifacts, at most one slice's share,
    /// and all that is left of its byte window.
    fn slice(self) -> PhysicalReclaimBudget {
        PhysicalReclaimBudget::new(reclaim_slice(self.spent), PASS_BYTES - self.bytes)
    }

    /// After a slice that spent its budget: the same pass when the slice
    /// spent its whole share (by retiring artifacts or discovering superseded
    /// inline generations), otherwise the round's next pass; `None` once the
    /// round ran `PASSES` passes.
    fn after_spent(self, reclaimed: PhysicalReclaimPass) -> Option<Self> {
        let step_work = reclaimed
            .retired_artifacts
            .max(reclaimed.discovered_superseded);
        let full = step_work == reclaim_slice(self.spent);
        let spent = self.spent.saturating_add(step_work);
        let bytes = self.bytes.saturating_add(reclaimed.retired_bytes);
        if full && spent < PASS_ARTIFACTS && bytes < PASS_BYTES {
            Some(Self {
                index: self.index,
                spent,
                bytes,
            })
        } else if self.index + 1 < PASSES {
            Some(Self {
                index: self.index + 1,
                ..Self::FIRST
            })
        } else {
            None
        }
    }
}

/// A repack slice that spent its whole share continues the phase; once a round
/// finishes repacking with any vacated generation, one trailing checkpoint
/// covers them for retirement before evacuation and reclaim.
fn after_repack(repacked: u64, pass: PhysicalSealedPageRepackPass) -> Phase {
    let full = pass.end == RepackEnd::BudgetExhausted
        && pass.repacked_generations == repack_slice(repacked);
    let repacked = repacked.saturating_add(pass.repacked_generations);
    if full && repacked < REPACK_GENERATIONS {
        return Phase::Repack { repacked };
    }
    if repacked > 0 {
        return Phase::RepackCheckpoint;
    }
    Phase::Evacuate {
        repacked: pass.end == RepackEnd::BudgetExhausted,
        moved: 0,
    }
}

/// An evacuation slice that spent its whole share continues the phase.
fn after_evacuation(repacked: bool, moved: u64, pass: PhysicalArenaEvacuationPass) -> Phase {
    let full =
        pass.end == EvacuationEnd::BudgetExhausted && pass.moved_extents == evacuation_slice(moved);
    let moved = moved.saturating_add(pass.moved_extents);
    if full && moved < EVACUATION_MOVES {
        return Phase::Evacuate { repacked, moved };
    }
    Phase::Reclaim {
        progressed: repacked || moved > 0 || pass.end == EvacuationEnd::AwaitingRetirement,
        pass: ReclaimPassProgress::FIRST,
    }
}

fn repack_slice(repacked: u64) -> u64 {
    SLICE_GENERATIONS.min(REPACK_GENERATIONS - repacked)
}

fn evacuation_slice(moved: u64) -> u64 {
    SLICE_MOVES.min(EVACUATION_MOVES - moved)
}

fn reclaim_slice(spent: u64) -> u64 {
    SLICE_ARTIFACTS.min(PASS_ARTIFACTS - spent)
}

#[cfg(test)]
#[path = "schedule_tests.rs"]
mod tests;
