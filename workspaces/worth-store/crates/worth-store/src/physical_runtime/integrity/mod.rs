mod diagnostics;
mod disposition;
#[cfg(feature = "recovery-runtime-owner")]
mod recovery_wal_admission;
pub(in crate::physical_runtime) mod resident_admission;
mod root_protocol_admission_denial;
mod scrub;

pub use diagnostics::{
    PhysicalRootProtocolRoute, ResidentAdmissionCounters, RootProtocolRouteCounters,
};
pub(in crate::physical_runtime) use diagnostics::{
    ResidentAdmissionCounterCells, RootProtocolRouteCounterCells,
};
pub use disposition::{
    DamagedPhysicalAuthorityObservation, DamagedPhysicalDerivedDisposition,
    IndeterminateDerivedRebuildability, IntactPhysicalAuthorityObservation,
    IntactPhysicalDerivedObservation, OwnerDispositionProjectionDenial,
    PhysicalArtifactDisposition, PhysicalArtifactRoleDisposition,
    RebuildablePhysicalDerivedObservation, UnknownDerivedRebuildability,
};
#[cfg(feature = "recovery-runtime-owner")]
pub use recovery_wal_admission::{
    IntegrityAdmittedRecoveryWalFrame, IntegrityAdmittedRecoveryWalSegment,
    IntegrityAdmittedRecoveryWalSegmentBuilder, PhysicalRecoveryWalInventoryBacking,
    RecoveryWalAllocationDenial, RecoveryWalIntegrityAdmissionDenial,
};
pub(in crate::physical_runtime) use resident_admission::carried_manifest::CarriedManifestFrames;
pub(in crate::physical_runtime) use resident_admission::carried_page::{
    CarriedInlinePageAdmission, CarriedInlinePageProjection,
};
pub(in crate::physical_runtime) use resident_admission::denial::ResidentIntegrityAdmissionDenial;
pub(in crate::physical_runtime) use resident_admission::extent::{
    admit_resident_extent_chunk, admit_resident_extent_manifest,
};
pub(in crate::physical_runtime) use resident_admission::load::ResidentAdmissionContext;
pub(in crate::physical_runtime) use resident_admission::page::{
    admit_resident_page, IntegrityAdmittedResidentPageBasis,
};
pub use root_protocol_admission_denial::RootProtocolAdmissionDenial;
pub use scrub::{
    ManagedPhysicalIntegrityScrubHandle, ManagedPhysicalIntegrityScrubProgress,
    ManagedPhysicalIntegrityScrubRequest, PhysicalIntegrityScrubCancellation,
    PhysicalIntegrityScrubCounters, PhysicalIntegrityScrubDeferral,
    PhysicalIntegrityScrubRequestDenial, PhysicalIntegrityScrubResume,
    PhysicalIntegrityScrubSource, PhysicalIntegrityScrubTarget,
    PhysicalIntegrityScrubWindowObservation,
};
pub(in crate::physical_runtime) use scrub::{
    PhysicalIntegrityScrubOwner, SelectedRecordScrubBasis,
};
