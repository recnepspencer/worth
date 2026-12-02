mod checkpoint_stream;
mod effect_classification;
mod effect_inventory;
mod effect_obligation;
mod format_mapping;
mod integrity_admission;
mod journal_counters;
mod locator;
mod observation;
#[cfg(feature = "recovery-runtime-owner")]
mod recovered_admission;

#[cfg(test)]
mod effect_classification_tests;
#[cfg(test)]
mod effect_obligation_tests;
#[cfg(test)]
mod format_mapping_tests;

pub(in crate::physical_runtime) use effect_classification::PhysicalEffectExposure;
pub(in crate::physical_runtime) use effect_inventory::PhysicalEffectRecoveryInventory;
pub(in crate::physical_runtime) use effect_obligation::{
    PhysicalEffectJournal, PreparedPhysicalEffect,
};
pub use journal_counters::PhysicalRecoveryJournalCounters;
pub use locator::{
    PhysicalCheckpointRecoveryAction, PhysicalWorkRecoveryLocator, PhysicalWorkRecoveryTarget,
};
pub use observation::{
    PhysicalWorkRecoveryAdmissionCounters, PhysicalWorkRecoveryAdmissionObservation,
    PhysicalWorkRecoveryAdmissionOutcome, PhysicalWorkRecoveryIngressRejection,
    PhysicalWorkRecoveryObservationSubject,
};
#[cfg(feature = "recovery-runtime-owner")]
pub(in crate::physical_runtime) use recovered_admission::admit_recovered_obligation;
