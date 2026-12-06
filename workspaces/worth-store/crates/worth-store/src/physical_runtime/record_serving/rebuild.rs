/// Access lane a reconstructive selected-root walk is declared under. Store's
/// layout owner admits rebuild reads only in its maintenance lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) enum AccessLaneClassification {
    Maintenance,
}

/// Lane contract carried by an admitted rebuild read.
#[derive(Clone, Copy)]
pub(in crate::physical_runtime) struct RebuildReadContract {
    lane: AccessLaneClassification,
}

impl RebuildReadContract {
    pub(in crate::physical_runtime) const fn lane(self) -> AccessLaneClassification {
        self.lane
    }
}

/// Store-private carried declaration for a reconstructive selected-root walk.
/// This is not an ordinary caller's permission to widen a foreground read.
#[derive(Clone, Copy)]
pub(in crate::physical_runtime) struct RebuildReadShape {
    contract: RebuildReadContract,
}

impl RebuildReadShape {
    pub(in crate::physical_runtime::record_serving) fn admit() -> Self {
        Self {
            contract: RebuildReadContract {
                lane: AccessLaneClassification::Maintenance,
            },
        }
    }

    pub(in crate::physical_runtime) const fn contract(self) -> RebuildReadContract {
        self.contract
    }
}
