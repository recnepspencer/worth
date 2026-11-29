#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkflowInstanceState {
    Ready,
    Completed,
    /// Ended by an explicit cancellation or a program adoption disposition;
    /// runs no further node. Effects it performed remain.
    Cancelled,
    /// Ended by an explicit migration; its successor continues the work.
    Migrated,
    /// Ended by an authored business action; its source stage and history remain.
    Terminated,
    /// Ended after an admitted advancement observed its total deadline.
    DeadlineElapsed,
}

impl WorkflowInstanceState {
    /// An unrouted deadline latches the state without removing live membership.
    pub const fn permits_live_membership(self) -> bool {
        matches!(self, Self::Ready | Self::DeadlineElapsed)
    }

    /// Current native record decoding, shared by read projections and command applicability.
    pub fn from_persisted_tag(tag: u64) -> Option<Self> {
        [
            Self::Ready,
            Self::Completed,
            Self::Cancelled,
            Self::Migrated,
            Self::Terminated,
            Self::DeadlineElapsed,
        ]
        .into_iter()
        .find(|state| state.persisted_tag() == tag)
    }

    pub const fn persisted_tag(self) -> u64 {
        match self {
            Self::Ready => 0,
            Self::Completed => 4,
            Self::Cancelled => 5,
            Self::Migrated => 6,
            Self::Terminated => 7,
            Self::DeadlineElapsed => 8,
        }
    }
}
