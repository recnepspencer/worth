mod checkpoint_basis;
mod handoff;
mod operation_fates;
mod recovery_allocation;
mod residue;
mod root_basis;
mod wal_tail;

pub use checkpoint_basis::PhysicalRecoveryCheckpointBasis;
pub use handoff::{
    PhysicalDurabilityCloseoutDenial, PhysicalDurabilityCloseoutOutcome,
    PhysicalDurabilityRecoveryHandoff,
};
pub(in crate::physical_runtime) use operation_fates::PhysicalIdempotencyCloseoutDenial;
pub use operation_fates::{
    PhysicalRecoveryAttemptBindingFact, PhysicalRecoveryCompletedMutationFact,
    PhysicalRecoveryOperationFact, PhysicalRecoveryOperationFate,
    PhysicalRecoveryOperationFateCounts, PhysicalRecoveryOperationFates,
    PhysicalRecoveryWalAttemptBinding,
};
pub use recovery_allocation::PhysicalRecoveryAllocationAdmission;
pub use residue::PhysicalArtifactResidueClassification;
pub use root_basis::PhysicalRecoveryRootBasis;
pub use wal_tail::{PhysicalRecoveryWalSegment, PhysicalRecoveryWalTail};
#[cfg(test)]
#[path = "mod_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;
