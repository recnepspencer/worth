mod admission_fault_interposition;
pub(super) mod allocation_probe;
mod arena_range_write;
mod artifact_append_handle;
mod artifact_directory_listing;
mod artifact_metadata_read;
mod artifact_mutation_coordination;
mod artifact_new_write;
mod artifact_publication_effect;
mod artifact_range_write_handle;
mod capability_profile;
mod capability_qualification;
mod directory_synchronization;
mod durability_admission;
mod fault_interposition;
mod fault_schedule_validation;
mod fault_selector;
mod filesystem_effects;
mod mutation_ownership;
mod mutation_ownership_process;
mod namespace_confinement;
mod operation_contract;
mod operation_outcome;
#[cfg(feature = "recovery-runtime-owner")]
mod resident_read;
mod root_qualification;
mod sealed_wal_frame_write;
mod sync_strength;
// Included to run the build script's own unit tests; the entry points only
// the build script calls are unused in this target.
#[allow(dead_code)]
#[path = "../../../build_support/storage_profile.rs"]
mod storage_profile;
