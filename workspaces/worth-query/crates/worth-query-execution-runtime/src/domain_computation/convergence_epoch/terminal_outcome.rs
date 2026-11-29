use super::core::WorthQueryConvergenceEpochCore;
use super::iteration_owner::outcomes::WorthQueryConvergenceIterationOutcome;
use super::terminal::WorthQueryConvergenceTerminal;
use super::{
    WorthQueryConvergenceDisposition, WorthQueryConvergenceIndeterminateCause,
    WorthQueryConvergenceTerminalKind,
};
use crate::domain_computation::managed_run::execution_lane::ExecutionLane;

pub(super) const fn semantic_terminal_kind(
    disposition: WorthQueryConvergenceDisposition,
) -> WorthQueryConvergenceTerminalKind {
    match disposition {
        WorthQueryConvergenceDisposition::Converged => WorthQueryConvergenceTerminalKind::Converged,
        WorthQueryConvergenceDisposition::StableWithoutProof => {
            WorthQueryConvergenceTerminalKind::StableWithoutProof
        }
        WorthQueryConvergenceDisposition::FeasibleIncumbent => {
            WorthQueryConvergenceTerminalKind::FeasibleIncumbent
        }
        WorthQueryConvergenceDisposition::Oscillating => {
            WorthQueryConvergenceTerminalKind::Oscillating
        }
        WorthQueryConvergenceDisposition::Indeterminate
        | WorthQueryConvergenceDisposition::Continue => {
            WorthQueryConvergenceTerminalKind::Indeterminate
        }
    }
}

pub(super) fn terminal_outcome<Epoch, Lane: ExecutionLane>(
    core: WorthQueryConvergenceEpochCore,
    run_terminal: Lane::Terminal,
    kind: WorthQueryConvergenceTerminalKind,
    indeterminate_cause: Option<WorthQueryConvergenceIndeterminateCause>,
) -> WorthQueryConvergenceIterationOutcome<Epoch, Lane> {
    match kind {
        WorthQueryConvergenceTerminalKind::Converged => {
            WorthQueryConvergenceIterationOutcome::Converged(WorthQueryConvergenceTerminal::new(
                core,
                run_terminal,
                indeterminate_cause,
            ))
        }
        WorthQueryConvergenceTerminalKind::StableWithoutProof => {
            WorthQueryConvergenceIterationOutcome::StableWithoutProof(
                WorthQueryConvergenceTerminal::new(core, run_terminal, indeterminate_cause),
            )
        }
        WorthQueryConvergenceTerminalKind::FeasibleIncumbent => {
            WorthQueryConvergenceIterationOutcome::FeasibleIncumbent(
                WorthQueryConvergenceTerminal::new(core, run_terminal, indeterminate_cause),
            )
        }
        WorthQueryConvergenceTerminalKind::Oscillating => {
            WorthQueryConvergenceIterationOutcome::Oscillating(WorthQueryConvergenceTerminal::new(
                core,
                run_terminal,
                indeterminate_cause,
            ))
        }
        WorthQueryConvergenceTerminalKind::Exhausted => {
            WorthQueryConvergenceIterationOutcome::Exhausted(WorthQueryConvergenceTerminal::new(
                core,
                run_terminal,
                indeterminate_cause,
            ))
        }
        WorthQueryConvergenceTerminalKind::Cancelled => {
            WorthQueryConvergenceIterationOutcome::Cancelled(WorthQueryConvergenceTerminal::new(
                core,
                run_terminal,
                indeterminate_cause,
            ))
        }
        WorthQueryConvergenceTerminalKind::Indeterminate => {
            WorthQueryConvergenceIterationOutcome::Indeterminate(
                WorthQueryConvergenceTerminal::new(core, run_terminal, indeterminate_cause),
            )
        }
    }
}
