mod claim_counts;
pub(crate) mod component_obligation;
pub(crate) mod frontier_index;
pub(crate) mod frontier_pin;
pub(crate) mod historical_cursor;
mod obligation_transfer;
mod observation_capacity;
pub(crate) use observation_capacity::ReservedObservationCapacity;
mod registry;
mod unique_component_pin;

pub(crate) use claim_counts::ComponentClaimKind;
pub(crate) use component_obligation::{
    HistoryRetentionObligation, ObservationRetentionObligation, ProductHeadRetentionObligation,
    PublicationRetentionObligation, RetainedPartialRetentionObligation,
};
pub(crate) use obligation_transfer::{ProductHeadRetentionTransfer, RetentionTransferReceipt};
pub(crate) use registry::{ReservedComponentPinPairCapacity, RuntimeWorldRetentionOwner};
pub(crate) use unique_component_pin::ExactComponentBasisKey;
#[cfg(test)]
pub(crate) use unique_component_pin::ExactComponentPinRequest;

pub use obligation_transfer::RetentionTransferDenial;
pub use registry::RetentionObligationDenial;
