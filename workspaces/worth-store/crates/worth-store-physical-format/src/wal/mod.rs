//! WAL segment topology, frame append planning, and verified segment inspection.
//!
//! Folded from the former `worth-store-wal` crate so WAL framing, segment
//! identity, and inspection share one owner with the frame codecs.

pub mod append;
pub mod artifact_store;
pub mod wal_topology;

mod writer_scratch;

pub use append::{
    plan_assembled_wal_frame_append, plan_wal_frame_append, PlannedWalFrameAppend,
    WalAppendFrontier, WalFramePlanningDenial,
};
pub use artifact_store::{
    inspect_bounded_wal_active_tail_with_evidence, inspect_complete_wal_segment,
    inspect_interrupted_wal_segment_start, inspect_verified_wal_active_tail,
    inspect_verified_wal_segment, prepare_wal_frame_append, wal_frame_integrity_scope_identity,
    InterruptedWalSegmentStart, InterruptedWalTail, VerifiedWalActiveTail, VerifiedWalArtifact,
    VerifiedWalFrame, VerifiedWalFramePayload, VerifiedWalSegment, WalActiveTailInspectionDenial,
    WalActiveTailInspectionFailure, WalArtifactInventory, WalArtifactInventoryIdentity,
    WalArtifactInventoryScan, WalArtifactObservation, WalArtifactObservationRead,
    WalArtifactScanCounters, WalArtifactStoreDenial, WalFrameAppendPlan,
    WalSegmentArtifactIdentity, WalSegmentInspection,
};
pub use wal_topology::{
    LogSequenceNumber, ReplayCursor, ReplayCursorSegment, WalFrameOrderingProof, WalLsnRange,
    WalOrigin, WalSegmentGeneration, WalSegmentId, WalSegmentScanRecord, WalTopologyDenial,
    WalTopologyDenialKind, WalTopologyScan, WAL_ORIGIN,
};
pub use writer_scratch::{WalFrameScratch, WalGroupScratch};

pub const PHYSICAL_MUTATION_ATTEMPT_BINDING_DOMAIN: &[u8] =
    b"store.physical.mutation-attempt-binding.v1";
