//! Typed answers to authorization questions.

/// Whether one ability is allowed on one row.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Decision {
    Allowed,
    Denied(DenialReason),
}

impl Decision {
    pub fn is_allowed(self) -> bool {
        self == Self::Allowed
    }
}

/// Why an ability was refused.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum DenialReason {
    /// The principal is suspended or unknown, so it holds no rights.
    PrincipalInactive,
    /// A live deny grant reaches the request; it dominates every allow.
    ExplicitDeny,
    /// No live allow grant reaches the request.
    NotGranted,
}

/// How a whole disclosure partition looks to one audience.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum PartitionAccess {
    /// Every row of the partition carries the needed rights, so a maintained
    /// summary of the whole partition discloses only what the audience sees.
    Whole,
    /// Rows may differ; each must be decided on its own and only the visible
    /// ones folded.
    PerRow,
    /// No row of the partition carries the needed rights.
    Hidden,
}
