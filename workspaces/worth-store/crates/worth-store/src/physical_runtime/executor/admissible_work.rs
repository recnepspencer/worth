//! Work that has not crossed a commit point and may be refused before effects.
use worth_execution::{CancellationToken, MonotonicDeadline};

use super::ExecutorRefusal;

/// The admission lane of one unit of physical work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IoLane {
    ForegroundRead,
    ForegroundCommit,
    BackgroundMaintenance,
}

impl IoLane {
    /// Whether the lane competes for the foreground share of the gate.
    pub const fn is_foreground(self) -> bool {
        !matches!(self, Self::BackgroundMaintenance)
    }
}

/// Refusable pre-effect work: its lane, its optional deadline and the
/// cancellation it observes. It carries no effect authority by itself.
#[derive(Debug, Clone, Copy)]
pub struct AdmissibleWork<'a> {
    lane: IoLane,
    deadline: Option<&'a MonotonicDeadline>,
    cancel: Option<&'a CancellationToken>,
}

impl<'a> AdmissibleWork<'a> {
    /// Work its caller can cancel through `cancel`.
    pub const fn new(lane: IoLane, cancel: &'a CancellationToken) -> Self {
        Self {
            lane,
            deadline: None,
            cancel: Some(cancel),
        }
    }

    /// Work no caller token governs: only executor shutdown, or a deadline
    /// added with [`Self::with_deadline`], refuses it. A dispatched command
    /// already checked its consumer's cancellation, and a request-funded pass
    /// observes its request's stop at every funded step.
    pub const fn shutdown_bound(lane: IoLane) -> Self {
        Self {
            lane,
            deadline: None,
            cancel: None,
        }
    }

    /// Bounds every wait of this work by `deadline`, sampled on the
    /// governed Execution clock.
    #[must_use]
    pub const fn with_deadline(mut self, deadline: &'a MonotonicDeadline) -> Self {
        self.deadline = Some(deadline);
        self
    }

    pub const fn lane(&self) -> IoLane {
        self.lane
    }

    pub const fn deadline(&self) -> Option<&'a MonotonicDeadline> {
        self.deadline
    }

    /// Whether only executor shutdown can refuse this work while it waits:
    /// it names neither a cancellation token nor a deadline.
    pub const fn is_shutdown_bound(&self) -> bool {
        self.cancel.is_none() && self.deadline.is_none()
    }

    /// The pre-effect refusal this work observes now, if any.
    pub fn check_before_effects(&self) -> Result<(), ExecutorRefusal> {
        if self.cancel.is_some_and(CancellationToken::is_cancelled) {
            return Err(ExecutorRefusal::Cancelled);
        }
        match self.deadline {
            Some(deadline) if deadline.is_elapsed() => Err(ExecutorRefusal::DeadlineExpired),
            _ => Ok(()),
        }
    }
}
