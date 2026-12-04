mod authority;
mod eligibility;
mod execution;
mod inventory_transition;
mod outcome;
mod work_port;

/// Issued by the retained-WAL recovery and reclamation boundary for a full
/// inventory traversal. The append owner has only point and frontier access.
pub(super) struct RecoveryScanToken(());

impl RecoveryScanToken {
    pub(super) fn at_checkpoint(_: &super::PhysicalWalCheckpointCutover<'_>) -> Self {
        Self(())
    }
}

use authority::{EligiblePhysicalWalReclamation, EligiblePhysicalWalSegmentReclamation};
pub(super) use eligibility::{
    plan_reclamation, segment_is_reclaimable, PhysicalWalReclamationEligibilityDenial,
    PhysicalWalReclamationPlan,
};
pub(in crate::physical_runtime) use execution::{
    PhysicalWalReclamationFoundation, PhysicalWalReclamationOwner,
};
pub use outcome::{PhysicalWalReclamationObservation, PhysicalWalReclamationReport};
use work_port::{PhysicalWalReclamationActionFailure, PhysicalWalReclamationWorkPort};

#[cfg(test)]
mod tests;
