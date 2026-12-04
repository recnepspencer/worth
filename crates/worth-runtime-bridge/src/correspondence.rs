pub(crate) mod admission;
mod admission_identity;
mod admission_outcome;
mod authored_readmission;
pub(crate) use authored_readmission::readmit_performed_correspondence;
mod authored_storage;
pub(crate) use authored_storage::{
    authored_binding_key_storage_bytes, authored_performed_storage_bytes,
    authored_registration_storage_bytes,
};
mod admitted_truth_identity;
mod batch_admission;
mod claim_origin;
pub(crate) use claim_origin::BridgeSemanticClaimOrigin;
mod delivery;
mod delivery_counters;
mod delivery_outcome;
mod delivery_preflight;
mod delivery_preparation;
mod installed_witness;
mod locality_lowering;
mod mapping_admission;
mod query_delivery;
mod rebuild_report;
mod registration;
mod resolution;
mod runtime_world_admission;
mod semantic_delivery_match;
mod semantic_dependency_binding;
mod semantic_dependency_candidate;
mod semantic_dependency_registry;
mod signal_admission;
mod signal_execution;
mod signal_graph_binding;
mod signal_target_declaration;
mod slot_allocation;
mod target_allocation;
mod target_mapping;

pub(crate) use batch_admission::{
    isolate_allocation_state, prepare_registered_correspondence_batch,
};
pub(crate) use mapping_admission::unique_mapping_id_for_dependency;
pub(crate) use semantic_dependency_registry::{
    AdmittedSemanticDependencyExtension, AdmittedSemanticDependencyRegistry,
};
pub(crate) use slot_allocation::AllocationSlotIdentity;
pub(crate) use slot_allocation::{
    CorrespondenceAllocationRegistry, SharedCorrespondenceAllocationRegistry,
};

pub use admission::CorrespondenceAdmissionOutcome;
pub use admission_identity::BridgeCorrespondenceAdmissionIdentity;
pub use admission_outcome::{
    BridgeCorrespondenceAdmissionFailure, BridgeCorrespondenceDeferred,
    BridgeCorrespondenceDeliveryStop, BridgeCorrespondenceDenial, BridgeCorrespondenceDenialKind,
    BridgeCorrespondenceRebindRequired, BridgeCorrespondenceStale, CorrespondenceAdmissionCounters,
};
pub use admitted_truth_identity::{
    BridgeAdmittedTruthCommitIdentity, BridgeAdmittedTruthRecordIdentity,
    BridgeAdmittedTruthSnapshotIdentity,
};
pub use delivery::CorrespondenceDeliveryOutcome;
pub use delivery_counters::CorrespondenceDeliveryCounters;
pub use delivery_outcome::{
    BridgeCorrespondenceDeliveryDenial, BridgeCorrespondenceDeliveryReceipt,
    BridgeDeliveredCorrespondenceChange, BridgeDeliveredCorrespondenceChangeSet,
};
pub(crate) use delivery_preparation::BridgePreparedCorrespondenceDelivery;
pub use installed_witness::{
    BridgeCorrespondenceBasis, BridgeCorrespondencePrecision, BridgeInstalledSemanticCorrespondence,
};
pub(crate) use installed_witness::{InstalledCorrespondenceTarget, ProvenCorrespondenceTargets};
pub use query_delivery::{
    assemble_granular_invalidation_delivery, bind_performed_signal_invalidation,
    BridgeDeliveredTruthChange, BridgeGranularInvalidationCoverage,
    BridgeGranularInvalidationDelivery, BridgePendingGranularInvalidations,
    BridgePerformedSignalInvalidation, BridgePerformedSignalInvalidationDenial,
    BridgeReleasedGranularInvalidations, BridgeScopedDeliveryTouches,
};
pub use rebuild_report::BridgeCorrespondenceRebuildReport;
pub use registration::BridgeSemanticCorrespondenceRegistration;
pub(crate) use runtime_world_admission::RuntimeWorldCorrespondenceBranches;
pub(crate) use runtime_world_admission::RuntimeWorldCorrespondenceInspectionLedger;
pub(crate) use runtime_world_admission::{
    admit_baseline, admit_installed_basis, admit_installed_basis_in, compare_current_basis,
    compare_current_basis_in,
};
pub(crate) use runtime_world_admission::{
    readmit_baseline, recorded_baseline, recorded_baseline_in,
};
pub use runtime_world_admission::{
    AdmittedRuntimeWorldCorrespondenceBasis, RuntimeWorldCorrespondenceAdmissionDenial,
    RuntimeWorldCorrespondenceInspectionCounters, RuntimeWorldCorrespondencePort,
};
pub use runtime_world_admission::{RecordedRuntimeWorldBaseline, RuntimeWorldBaselineRefusal};
pub(crate) use semantic_dependency_binding::BridgeInstalledBindingKey;
pub use semantic_dependency_candidate::{
    BridgeSemanticDependencyCandidate, BridgeSemanticDependencyCandidateParts,
    BridgeSemanticLocality,
};
pub use signal_execution::BridgePreparedScopedSignalInvalidation;
pub use signal_graph_binding::BridgeSignalGraphBinding;
pub use signal_input_changes::{
    BridgeBranchSignalInputChanges, BridgeSignalInputKey, BridgeSignalInputTruthClass,
};
pub use signal_target_declaration::BridgeSignalAspectTargetDeclaration;
pub(crate) use signal_target_declaration::BridgeSignalSlotRequest;

mod signal_failure;
mod signal_input_changes;
pub use signal_failure::BridgeCorrespondenceSignalFailure;
#[cfg(test)]
#[path = "correspondence_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;
pub(crate) mod scoped_recipe;
pub use scoped_recipe::observe_scoped_recipe_edits_for_test;
pub(crate) use scoped_recipe::ScopedRecipeRegistry;
