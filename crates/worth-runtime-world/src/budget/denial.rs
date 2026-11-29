/// A separately bounded Runtime World population or byte budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeWorldBudgetResource {
    LiveProductBranches,
    RetainedCompositeCommits,
    HistoryMetadataBytes,
    ActiveObservations,
    ActivePublicationAttempts,
    RetainedProductUnpublishedRecords,
    RetainedPartialMetadataBytes,
    UniqueExactComponentPins,
    InFlightPinAcquisitionReservations,
    OwnerCreatedComponentCustodyRecords,
}

/// Construction or later admission was rejected by one named bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeWorldBudgetDenial {
    ZeroLimit {
        resource: RuntimeWorldBudgetResource,
    },
    SizeOverflow {
        resource: RuntimeWorldBudgetResource,
        value: u64,
    },
}

impl RuntimeWorldBudgetDenial {
    pub const fn resource(self) -> RuntimeWorldBudgetResource {
        match self {
            Self::ZeroLimit { resource } | Self::SizeOverflow { resource, .. } => resource,
        }
    }
}

use worth_execution::report::Disposition::CorrectInput;

crate::denial_report::world_denial_report!(RuntimeWorldBudgetDenial, "budget", {
    Self::ZeroLimit { .. } => (
        "zero_limit",
        "The World resource limit must be positive.",
        (InvalidInput, CorrectInput)
    ),
    Self::SizeOverflow { .. } => (
        "size_overflow",
        "The World resource limit exceeds the representable size.",
        (InvalidInput, CorrectInput)
    ),
});
