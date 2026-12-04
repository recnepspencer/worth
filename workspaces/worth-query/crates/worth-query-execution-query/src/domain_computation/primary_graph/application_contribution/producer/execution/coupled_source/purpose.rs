//! Read posture for admitting a coupled producer source.

/// A source description is distinct from selecting a prepared or current output.
#[derive(Clone, Copy, Eq, PartialEq)]
pub enum CoupledSourceReadPurpose {
    Route,
    OutputPreparation,
    /// A strict prerequisite just published inside this settlement candidate.
    SettlementAfterPrerequisite,
    /// Output preparation of a reopened derivation (PR C R2): never reuses a
    /// prepared route or a verified output, so normal admission derives it.
    Supersede,
}

impl CoupledSourceReadPurpose {
    pub(super) fn can_read_prepared(self) -> bool {
        matches!(
            self,
            Self::OutputPreparation | Self::SettlementAfterPrerequisite
        )
    }
}
