//! Convergence epoch progression with lane-specific authority payloads.

pub enum WorthQueryConvergenceStepOutcome<Active, Paused, Chunk, Iteration> {
    ForeignAdvancementPhase(Active),
    Continue(Paused),
    ChunkReady(Chunk),
    Completed(Iteration),
    Terminal(Iteration),
}

use super::super::terminal::{
    WorthQueryCancelled, WorthQueryConverged, WorthQueryConvergenceTerminal, WorthQueryExhausted,
    WorthQueryFeasibleIncumbent, WorthQueryIndeterminate, WorthQueryOscillating,
    WorthQueryStableWithoutProof,
};
use crate::domain_computation::managed_run::execution_lane::ExecutionLane;

pub enum WorthQueryConvergenceIterationOutcome<Epoch, Lane: ExecutionLane> {
    Continue(Epoch),
    Converged(WorthQueryConvergenceTerminal<WorthQueryConverged, Lane>),
    StableWithoutProof(WorthQueryConvergenceTerminal<WorthQueryStableWithoutProof, Lane>),
    FeasibleIncumbent(WorthQueryConvergenceTerminal<WorthQueryFeasibleIncumbent, Lane>),
    Oscillating(WorthQueryConvergenceTerminal<WorthQueryOscillating, Lane>),
    Exhausted(WorthQueryConvergenceTerminal<WorthQueryExhausted, Lane>),
    Cancelled(WorthQueryConvergenceTerminal<WorthQueryCancelled, Lane>),
    Indeterminate(WorthQueryConvergenceTerminal<WorthQueryIndeterminate, Lane>),
}
