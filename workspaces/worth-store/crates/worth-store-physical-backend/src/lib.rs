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

mod durability_profile;
mod execution;
mod facade;
mod filesystem_media;
mod heavy_fixture;
mod io_capability;
mod offline_media;
#[cfg(not(feature = "certification-test-authority"))]
pub mod ordinary_authority_compile_fail;
#[cfg(feature = "recovery-runtime-owner")]
mod recovery_media;
#[cfg(feature = "recovery-runtime-owner")]
pub mod recovery_read_compile_fail;
pub(crate) use execution::queue::BackendQueueExecutionAuthority;
pub use facade::*;
