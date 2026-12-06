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
    cancel: &'a CancellationToken,
}

impl<'a> AdmissibleWork<'a> {
    pub const fn new(lane: IoLane, cancel: &'a CancellationToken) -> Self {
        Self {
            lane,
            deadline: None,
            cancel,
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

    pub const fn cancellation(&self) -> &'a CancellationToken {
        self.cancel
    }

    /// The pre-effect refusal this work observes now, if any.
    pub fn check_before_effects(&self) -> Result<(), ExecutorRefusal> {
        if self.cancel.is_cancelled() {
            return Err(ExecutorRefusal::Cancelled);
        }
        match self.deadline {
            Some(deadline) if deadline.is_elapsed() => Err(ExecutorRefusal::DeadlineExpired),
            _ => Ok(()),
        }
    }
}
