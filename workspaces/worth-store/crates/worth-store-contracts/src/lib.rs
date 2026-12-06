//! Store contract vocabulary.
//!
//! External callers cannot mint physical authority witnesses directly:
//!
//! ```compile_fail
//! use worth_store_contracts::{
//!     PhysicalAuthorityScope, StorePhysicalAuthorityWitness, ROADMAP_2_S1_SCOPE,
//! };
//!
//! let _forged = StorePhysicalAuthorityWitness {
//!     roadmap_scope: ROADMAP_2_S1_SCOPE,
//!     authority_scope: PhysicalAuthorityScope::PhysicalEvidenceExport,
//! };
//! ```

#![forbid(unsafe_code)]

mod artifact_identity;
mod contract_error;
mod corruption_handoff_damage_case;
mod durable_artifact_family_id;
mod handoff_readiness;
mod physical_authority;
mod resources;
mod roadmap_scope;

pub use artifact_identity::{StableArtifactId, StableDigest};
pub use contract_error::{StoreContractError, StoreContractResult};
pub use corruption_handoff_damage_case::CorruptionHandoffDamageCase;
pub use durable_artifact_family_id::DurableArtifactFamilyId;
pub use handoff_readiness::{
    AcceptedHandoffReadiness, HandoffEvidenceDigestSet, S0HandoffArtifactKind,
};
pub use physical_authority::{
    PhysicalAuthorityBoundaryInstance, PhysicalAuthorityScope, StorePhysicalAuthorityWitness,
    ROADMAP_2_PRIMARY_PHYSICAL_BOUNDARY, ROADMAP_2_REPLAY_PHYSICAL_BOUNDARY,
};
pub use resources::{
    BackgroundPressureDeclaration, BackgroundPressureKind, QueueProducerKind,
    QueueProducerResourceShape,
};
pub use roadmap_scope::{
    RoadmapScope, ROADMAP_2_ASPECT_NATIVE_GATE_SCOPE, ROADMAP_2_S1_SCOPE, ROADMAP_2_SCOPE,
};
