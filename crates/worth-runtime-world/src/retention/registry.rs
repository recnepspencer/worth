//! Exact component-pin registry vocabulary and transferred publication proof.

use crate::identity::RuntimeWorldOwnerIdentity;

mod owner;

pub(crate) use owner::{ReservedComponentPinPairCapacity, RuntimeWorldRetentionOwner};

/// Why the Runtime World could not issue an exact component dependency claim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RetentionObligationDenial {
    ForeignOwner {
        expected: RuntimeWorldOwnerIdentity,
        actual: RuntimeWorldOwnerIdentity,
    },
    InvalidComponentPair,
    HistoryDependency(super::RetentionTransferDenial),
    ObservationCapacityExhausted,
    UniquePinCapacityExhausted {
        maximum_unique_component_pins: Option<usize>,
    },
    InFlightAcquisitionCapacityExhausted {
        maximum_in_flight_reservations: Option<usize>,
    },
    DependencyCountExhausted,
    LeaseIdentityExhausted,
    Relational(worth_relational::facade::branch::RelationalBranchBasisDenial),
    Signal(worth_signal::facade::branch::SignalBranchRetentionAcquisitionDenial),
    OwnerOperationPanicked,
}

use worth_execution::report::Disposition::{CorrectInput, Escalate, Final, Reauthorize, Retry};
use worth_execution::report::RetryHint::AfterBackoff;

crate::denial_report::world_denial_report!(RetentionObligationDenial, "retention_obligation", {
    Self::ForeignOwner { .. } => (
        "foreign_owner",
        "The retention obligation belongs to another World owner.",
        (Authorization, Reauthorize)
    ),
    Self::InvalidComponentPair => (
        "invalid_component_pair",
        "The component pair is invalid for this World retention obligation.",
        (InvalidInput, CorrectInput)
    ),
    Self::HistoryDependency(cause) => (
        "history_dependency",
        "A history dependency prevented World retention.",
        (from cause)
    ),
    Self::ObservationCapacityExhausted => (
        "observation_capacity_exhausted",
        "No World observation capacity is available for retention.",
        (Exhausted, Retry(AfterBackoff))
    ),
    Self::UniquePinCapacityExhausted { .. } => (
        "unique_pin_capacity_exhausted",
        "No unique World component pin capacity is available.",
        (Exhausted, Retry(AfterBackoff))
    ),
    Self::InFlightAcquisitionCapacityExhausted { .. } => (
        "in_flight_acquisition_capacity_exhausted",
        "No World in-flight retention reservation is available.",
        (Exhausted, Retry(AfterBackoff))
    ),
    Self::DependencyCountExhausted => (
        "dependency_count_exhausted",
        "The World retention dependency count is exhausted.",
        (Exhausted, Final)
    ),
    Self::LeaseIdentityExhausted => (
        "lease_identity_exhausted",
        "The World retention lease identity sequence is exhausted.",
        (Exhausted, Final)
    ),
    Self::Relational(cause) => (
        "relational",
        "Relational refused the World retention obligation.",
        (from cause)
    ),
    Self::Signal(cause) => (
        "signal",
        "Signal refused the World retention obligation.",
        (via crate::denial_report::signal_retention(cause))
    ),
    Self::OwnerOperationPanicked => (
        "owner_operation_panicked",
        "A component owner panicked during World retention.",
        (Defect, Escalate)
    ),
});
