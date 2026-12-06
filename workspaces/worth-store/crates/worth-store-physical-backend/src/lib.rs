#![forbid(unsafe_code)]
// Owner-free dependency graphs retain passive media vocabulary but cannot
// activate the filesystem-owner graph. All-feature CI still denies dead code.
#![cfg_attr(not(feature = "store-runtime-owner"), allow(dead_code))]
//! Backend/media capability witnesses cannot be synthesized from raw fields:
//! ```compile_fail
//! use worth_store_physical_backend::AdmittedBackendCapabilityWitness;
//! let _forged = AdmittedBackendCapabilityWitness {
//!     profile: todo!(),
//!     evidence_class: todo!(),
//!     support: todo!(),
//!     media_assumptions: todo!(),
//!     rebind_triggers: todo!(),
//!     confidence_limits: todo!(),
//! };
//! ```
//! Claim witnesses cannot be constructed by copying backend labels or rows:
//! ```compile_fail
//! use worth_store_physical_backend::BackendCapabilityClaimWitness;
//! let _forged = BackendCapabilityClaimWitness {
//!     profile: todo!(),
//!     evidence_class: todo!(),
//!     kind: todo!(),
//! };
//! ```
//! Raw probe rows or terminal projections cannot stand in for Store-owned
//! capability evidence at the public admission boundary:
//! ```compile_fail
//! use worth_store_physical_backend::{
//!     BackendCapabilityAdmissionRequest, BackendCapabilitySupportSet,
//!     BackendMediaAssumptionSet, BackendRebindTriggers, BackendTargetProfile,
//! };
//! struct RawProbeRow;
//! struct TerminalProjection;
//! let _request = BackendCapabilityAdmissionRequest::new(
//!     BackendTargetProfile::PosixFileFsyncDirSync,
//!     RawProbeRow,
//!     BackendCapabilitySupportSet::all_supported(),
//!     BackendMediaAssumptionSet::platform_file_defaults(),
//!     TerminalProjection,
//! );
//! ```
//! Backend residue observations cannot be minted from raw caller fields:
//! ```compile_fail
//! use worth_store_physical_backend::{
//!     BlobBackendResidueObservation, BlobBackendResidueObservationKind,
//! };
//!
//! let _forged = BlobBackendResidueObservation::observed(
//!     BlobBackendResidueObservationKind::OrphanedPlacementResidue,
//!     "copied-object-key",
//! );
//! ```
//! Backend residue evidence cannot be minted from copied tokens plus a copied
//! capability claim:
//! ```compile_fail
//! use worth_store_physical_backend::{
//!     BackendCapabilityClaimWitness, BlobBackendResidueObservation,
//!     BlobBackendResidueObservationKind,
//! };
//! let capability: BackendCapabilityClaimWitness = todo!();
//! let _forged = BlobBackendResidueObservation::from_store_backend_residue_scan(
//!     capability,
//!     BlobBackendResidueObservationKind::OrphanedPlacementResidue,
//!     "copied-object-key",
//! );
//! ```
//! Backend manifest evidence cannot be minted from copied digest/scope fields:
//! ```compile_fail
//! use worth_store_physical_backend::{
//!     BackendCapabilityClaimWitness, BlobPhysicalManifestObservation,
//! };
//! let capability: BackendCapabilityClaimWitness = todo!();
//! let _forged = BlobPhysicalManifestObservation::from_store_backend_manifest_traversal(
//!     capability, "copied-digest", 1, "copied-digest", 1, todo!(), true,
//! );
//! ```
//! Queue execution completion cannot be minted from ordinary caller-supplied
//! fields in production builds:
//! ```compile_fail
//! use worth_store_physical_backend::BackendQueueExecutionCompletion;
//! let _forged = BackendQueueExecutionCompletion::completed(todo!(), todo!());
//! ```
//! Queue execution tickets are backend-issued authority; ordinary callers cannot
//! construct them from replay bindings:
//! ```compile_fail
//! use worth_store_physical_backend::BackendQueueExecutionTicket;
//! let _forged = BackendQueueExecutionTicket::from_backend_authority(todo!(), todo!());
//! ```
//! Ordinary callers cannot issue queue execution tickets from caller-supplied
//! replay bindings and a borrowed capability witness in production builds:
//! ```compile_fail
//! use worth_store_physical_backend::{
//!     AdmittedBackendCapabilityWitness, BackendQueueExecutionAdaptation,
//!     BackendQueueExecutionAuthority, BackendQueueExecutionPlanBinding,
//! };
//! fn worth_ticket(
//!     binding: BackendQueueExecutionPlanBinding,
//!     witness: &AdmittedBackendCapabilityWitness,
//! ) {
//!     let _ = BackendQueueExecutionAuthority::store_owned().issue_ticket(
//!         binding,
//!         witness,
//!         BackendQueueExecutionAdaptation::None,
//!     );
//! }
//! ```
extern crate self as worth_store_physical_backend;

mod backup_materialization;
mod directory_durability;
mod durability_profile;
mod execution;
pub mod external_recovery_compile_fail;
mod facade;
mod filesystem_media;
mod heavy_fixture;
mod io_capability;
mod offline_media;
mod operational_control;
#[cfg(not(feature = "certification-test-authority"))]
pub mod ordinary_authority_compile_fail;
mod placement_observation;
mod recovery_durability;
#[cfg(feature = "recovery-runtime-owner")]
mod recovery_media;
#[cfg(feature = "recovery-runtime-owner")]
pub mod recovery_read_compile_fail;
mod recovery_staging;
pub(crate) use execution::queue::BackendQueueExecutionAuthority;
pub use facade::*;
