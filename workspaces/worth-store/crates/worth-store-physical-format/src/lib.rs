//! Store physical format vocabulary and the physical-integrity validation
//! ([`integrity`]) that checks untrusted bytes against it.
//!
//! Construction-boundary compile-fail proofs live in [`physical_format_compile_fail`]
//! and the internal `compile_fail` module tree.
#![forbid(unsafe_code)]

pub use worth_foundational_identities::facade::CanonicalDigestId;

pub mod access;
pub mod integrity;
pub mod integrity_declarations;
pub mod physical_work_obligation;
pub mod wal;
pub mod wal_frame;

mod aspect_boundary;
mod store_authority;
mod store_contract;

mod arena_frame;
mod binary_format;
mod blob_manifest;
mod blob_manifest_residue_cleanup;
mod blob_manifest_residue_cleanup_v2;
mod blob_record;
mod bootstrap;
mod btree_node;
mod canonical_redo;
mod checkpoint;
#[cfg(feature = "certification-test-authority")]
pub use record_framing::certification_crc32c_invocations;
mod compile_fail;
mod denial;
mod derived_family_root_directory;
mod extent_record;
mod format_identity;
mod generation;
mod manifest;
mod page_record;
mod physical_artifact_read_range;
mod physical_data_frame_identity;
mod tier_epoch_activation;
pub use physical_artifact_read_range::{PhysicalArtifactReadRange, PhysicalArtifactReadTarget};
mod extent_copy;
mod placement;
mod record_framing;
mod record_identity;
mod recovery_projection;
mod reference;
mod rewrite_redo;
pub use extent_copy::{
    payload_is_extent_copy_any, PhysicalExtentCopyDenial, PhysicalExtentCopyIntent,
    PhysicalExtentCopyRecord, PhysicalExtentCopyResolution, PhysicalExtentCopyResolutionKind,
    EXTENT_COPY_DOMAIN,
};
mod root_selector;
pub mod store_namespace;

// Store contract, current-authority, and aspect-native boundary vocabulary
// (folded from the former contracts, authority, and aspect-native crates).
pub use aspect_boundary::*;
pub use store_authority::*;
pub use store_contract::*;

// Lifecycle-ordered public exports (≤12 groups).
pub use access::counters::PhysicalLayoutAccessCounterSnapshot;
pub use access::grammar::{
    PhysicalLayoutAccessConstraint, PhysicalLayoutAccessFamily, PhysicalLayoutAccessPattern,
    UnsupportedPhysicalLayoutAccess,
};
pub use arena_frame::{
    ArenaExtentFrameIdentity, ExtentAllocationGeneration, ExtentArenaFrameLayout, ExtentArenaId,
    ExtentArenaRange, ExtentChunkFrame, EXTENT_ARENA_MANIFEST_FRAME_BYTES,
};
pub use binary_format::{
    AllocationClassKind, PhysicalAlignmentClass, PhysicalAlignmentSite, PhysicalBinaryFormatError,
    PhysicalPageSizeClass, PhysicalRecordByteOrder, PhysicalRecordFormatDeclaration,
    PhysicalRecordFormatDeclarationBuilder, PhysicalRecordFormatDenial,
    PhysicalRecordFormatVersion, PhysicalRecordIntegrity, PhysicalRecordRootProtocol,
};
pub use blob_manifest::{
    BlobPhysicalManifestDenial, BlobPhysicalManifestDenialKind, BlobPhysicalManifestRow,
    BlobPhysicalManifestRowKind, BlobPhysicalManifestValidation,
};
pub use blob_manifest_residue_cleanup::{
    payload_is_blob_manifest_residue_cleanup, BlobManifestResidueCleanupDenial,
    BlobManifestResidueCleanupPhaseV1, BlobManifestResidueCleanupV1,
    BLOB_MANIFEST_RESIDUE_CLEANUP_DOMAIN,
};
pub use blob_manifest_residue_cleanup_v2::{
    payload_is_blob_manifest_residue_cleanup_any, payload_is_blob_manifest_residue_cleanup_v2,
    BlobManifestResidueCleanup, BlobManifestResidueCleanupV2, OriginalDropProofV1,
    ReservedDropRecordV1, BLOB_MANIFEST_RESIDUE_CLEANUP_V2_DOMAIN,
};
pub use blob_record::{
    blob_record_v1_validation_digest, decode_blob_record, validate_blob_record_header,
    BlobAbandonmentReasonV1, BlobChunkFrameV1, BlobChunkOccurrenceV1, BlobChunkReuseClaimV1,
    BlobChunkReuseClaimV2, BlobDedupeQuarantineV1, BlobGenerationPublicationV1,
    BlobReclaimDescriptorV1, BlobReclaimDescriptorV2, BlobReclaimDescriptorV3,
    BlobReclaimSourceBasisV1, BlobReclaimSourceKind, BlobRecordDenial, BlobRecordKind,
    BlobRecordV1, BlobSessionAbandonedV1, BlobSessionDeclarationV1, BlobSessionFrontierV1,
    BlobTreeEntryV1, BlobTreeNodeKind, BlobTreeNodeV1, BlobTreeOccurrenceV1,
    DecodedBlobChunkFrameV1, DropSetManifestV1, DropSetManifestV2, DropSetManifestV2View,
    DropSetManifestV3, DropSetManifestV3View, FailedIngestReclaimBasisV1,
    OriginalDropReservationRequestV1, OriginalDropReservedV1, ReleasedDropCustodyV1,
    ReleasedDropPredecessorV1, ReleasedGenerationReclaimBasisV1, ValidatedBlobRecordHeader,
    BLOB_CHUNK_FRAME_MAX_BYTES, BLOB_CONTROL_FRAME_MAX_BYTES, BLOB_RECORD_HEADER_BYTES,
    BLOB_RECORD_VERSION, BLOB_TREE_NODE_FRAME_MAX_BYTES, MAXIMUM_DROP_SET_RECORDS,
};
pub use bootstrap::{
    BootstrapCatalog, BootstrapCatalogDenial, CurrentRootCatalogEntry,
    CurrentRootCatalogGeneration, BOOTSTRAP_CATALOG_BYTES,
};
pub use btree_node::{
    BTreeNodeCellV1, BTreeNodeDenial, BTreeNodeKind, BTreeNodeV1, BTREE_NODE_HEADER_BYTES,
    BTREE_NODE_VERSION, NAMED_BLOB_CHUNK_TREE, NAMED_BLOB_OBJECT_TREE,
};
pub use canonical_redo::{
    decode_canonical_redo_v3, decode_canonical_redo_v3_with_distinct_and_storage,
    decode_canonical_redo_v3_with_storage, CanonicalRedoExtentCoordinate, CanonicalRedoTarget,
    CanonicalRedoTargetIdentity, CanonicalRedoWireDenial, CanonicalRedoWireRecord,
    CANONICAL_REDO_V3_DOMAIN,
};
pub use checkpoint::{
    checkpoint_certificate_frame_bytes, checkpoint_stream_encoded_digest,
    decode_checkpoint_backup_artifact_from_reader, decode_checkpoint_binding_record,
    decode_checkpoint_certificate, encode_checkpoint_certificate,
    encode_checkpoint_certificate_in_reserved, release_checkpoint_batch_records_digest_v1,
    CheckpointBackupArtifact, CheckpointBackupArtifactDecodeDenial,
    CheckpointBackupArtifactDecodeObservation, CheckpointBackupArtifactDecodeRequest,
    CheckpointBackupArtifactInput, CheckpointBindingCompactionEncoder,
    CheckpointBindingCompactionHeader, CheckpointBindingRecordFrameLength,
    CheckpointCertificateKind, CheckpointDirtyFrameBasis, CheckpointRootBasis,
    CheckpointSelectiveRecordAggregate, CheckpointSelectiveRecordSummary,
    CheckpointStreamDecodeDenial, CheckpointStreamEncoder, CheckpointStreamEncodingDenial,
    CheckpointStreamFooter, CheckpointWalSourceRange, DecodedCheckpointBackupArtifact,
    PersistedCompactionProductRole, PhysicalCheckpointIdentity, PhysicalCheckpointSecurityBinding,
    PhysicalCheckpointSource, ReleaseCheckpointAccumulatorV1, ReleaseCheckpointAccumulatorV2,
    ReleaseCheckpointBatchV1, ReleaseCheckpointCertificateDenial, ReleaseCheckpointCertificateV1,
    ReleaseCheckpointNoReleaseV1, ReleasedDropCumulativeEvidenceV1, ReleasedDropTipProvenanceV1,
    ReleasedDropWalFateWitnessV1, TierEpochCheckpointCertificateDenial,
    TierEpochCheckpointCertificateV1, TierEpochWalFrameWitnessV1,
    CHECKPOINT_BINDING_COMPACTION_HEADER_RECORD_BYTES, CHECKPOINT_BINDING_RECORD_PREFIX_BYTES,
    CHECKPOINT_CERTIFICATE_PREFIX_BYTES, CHECKPOINT_CERTIFICATE_RECORD_OVERHEAD_BYTES,
    CHECKPOINT_CERTIFIED_FOOTER_RECORD_BYTES, CHECKPOINT_CERTIFIED_SCHEMA,
    CHECKPOINT_DIRTY_FRAME_RECORD_BYTES, CHECKPOINT_STREAM_FOOTER_RECORD_BYTES,
    CHECKPOINT_STREAM_HEADER_RECORD_BYTES, MAX_CHECKPOINT_BINDING_RECORD_BYTES,
    MAX_CHECKPOINT_CERTIFICATE_BYTES, MAX_CHECKPOINT_CERTIFICATE_RECORDS,
    PHYSICAL_MUTATION_BINDING_COMPACTION_RECORD_DOMAIN,
    RELEASE_CHECKPOINT_ACCUMULATOR_V2_WIRE_BYTES, RELEASE_CHECKPOINT_ACCUMULATOR_WIRE_BYTES,
    RELEASE_CHECKPOINT_BATCH_WIRE_BYTES, RELEASE_CHECKPOINT_NO_RELEASE_WIRE_BYTES,
    RELEASE_CHECKPOINT_TIP_WIRE_BYTES, TIER_EPOCH_CHECKPOINT_CERTIFICATE_WIRE_BYTES,
};
pub use denial::PhysicalVocabularyError;
pub use derived_family_root_directory::{
    DerivedFamilyDirectoryDenial, DerivedFamilyRootDirectoryV1, DerivedFamilyRootEntry,
    ValidatedDerivedFamilyRootDirectoryHeader, MAX_DERIVED_FAMILY_ROOTS,
};
pub use extent_record::{
    decode_extent_chunk, decode_extent_chunk_with_page_lsn, encode_extent_chunk,
    extent_payload_digest, prepare_extent_chunk, prepare_extent_chunk_reusing,
    ExtentChunkCoordinate, ExtentFrameDenial, ExtentPayloadDigestCalculator,
    DURABLE_EXTENT_FRAME_HEADER_BYTES, EXTENT_CHUNK_METADATA_BYTES,
};
pub use format_identity::{
    PhysicalExtentId, PhysicalGeneration, PhysicalPageId, PhysicalRecordSlot,
    PhysicalRootReference, PhysicalSegmentId,
};
pub use generation::{
    ExtentGenerationCell, ExtentGenerationCellBuilder, FreeSpaceReuseAddress, FreeSpaceReuseCell,
    FreeSpaceReuseCellBuilder, PageGenerationCell, PageGenerationCellBuilder,
    PhysicalCellReuseDomain, PhysicalGenerationAuthority, PhysicalGenerationAuthorityScope,
    PhysicalGenerationOwner, RecordExtentGenerationCell, RecordExtentGenerationCellBuilder,
    RootPublicationCell, RootPublicationCellBuilder, SegmentGenerationCell,
    SegmentGenerationCellBuilder, SlotGenerationCell, SlotGenerationCellBuilder,
};
pub use manifest::{
    arena_tier_at_epoch, durable_root_manifest_frame_digest, maximum_current_root_entries,
    maximum_segment_manifest_pages, required_tree_level, verify_release_custody_head_controls,
    verify_release_custody_head_controls_view, verify_release_custody_head_successor,
    verify_release_custody_head_successor_view, BoundedFreeSpaceMembershipBlockDecodeDenial,
    BoundedRootRoutingBlockDecodeDenial, BoundedSegmentMembershipBlockDecodeDenial,
    CurrentPhysicalRecordPlacement, DerivedFamilyRootDirectoryBinding, DurableArtifactCrc32c,
    DurableExtentManifest, DurableExtentRecordPlacement, DurableFreeSpaceManifestHeader,
    DurableInlineRecordPlacement, DurablePhysicalRootManifest, DurablePhysicalRootManifestBuilder,
    FreeSpaceBlockReference, FreeSpaceHeaderScopeIdentity, FreeSpaceKey,
    FreeSpaceMembershipBlockDecodeLimits, FreeSpaceMembershipBlockScopeIdentity,
    FreeSpaceRoutingDenial, IndexedThroughBlobPublication, InlinePageFreeFrontier,
    ManifestBlockReference, MembershipManifestDenial, PhysicalFreeSpaceMembershipBlock,
    PhysicalInventoryTranscriptBuilderV1, PhysicalInventoryTranscriptDenial,
    PhysicalInventoryTranscriptV1, PhysicalRootRoutingBlock, PhysicalRootRoutingBlockView,
    PhysicalSegmentMembershipBlock, PhysicalTierClass, PhysicalTreeIdentity, RecordAllocationClass,
    RecordAnchor, RecordAnchorAdvance, RecordAnchorAdvanceDenial, RecordAnchorName,
    RecordAnchorTable, RecordFreeSpaceManifestEntry, RecordFreeSpaceRegion,
    RecordSegmentPageManifestEntry, ReleaseCustodyHeadBlockReferenceV1, ReleaseCustodyHeadBlockV1,
    ReleaseCustodyHeadBlockViewV1, ReleaseCustodyHeadControlIdentityV1, ReleaseCustodyHeadDenial,
    ReleaseCustodyHeadEntryV1, ReleaseCustodyHeadKeyV1, ReleaseCustodyHeadMutationV1,
    ReleaseCustodyHeadNodeWriteV1, ReleaseCustodyHeadPathNodeV1, ReleaseCustodyHeadRosterDigestV1,
    ReleaseCustodyHeadTransitionLimitsV1, ReleaseCustodyHeadTransitionV1, RootManifestDenial,
    RootRoutingBlockDecodeLimits, RootRoutingBlockDenial, RootRoutingBlockPreflight,
    RootRoutingBlockScopeIdentity, RootRoutingCoordinateKey, SegmentManifestBlockReference,
    SegmentMembershipBlockDecodeLimits, SegmentMembershipBlockDenial,
    SegmentMembershipBlockScopeIdentity, SegmentPageKey, SelectedRecordContentClass,
    SelectedRecordRouteMetadata, MAXIMUM_RECORD_ANCHORS, MAXIMUM_ROOT_MANIFEST_FRAME_BYTES,
    RECORD_ANCHOR_NAME_BYTES,
};
pub use page_record::{
    append_inline_records_owned, append_unsealed_inline_records, decode_inline_record,
    encode_inline_page, encode_unsealed_inline_page, inspect_inline_page,
    inspect_inline_page_records, rebase_inline_page_generation, AppendedInlineRecord,
    InlinePageDenial, InlinePageGeometry, InlinePageRecordDescriptor, InlineRecordAppend,
    InlineRecordRange, DURABLE_INLINE_PAGE_PREFIX_BYTES, DURABLE_INLINE_SLOT_BYTES,
};
pub use physical_data_frame_identity::{
    certified_absent_prior_image_digest, write_persisted_physical_data_frame_identity,
    PersistedPhysicalDataFrameSubject,
};
pub use physical_work_obligation::PhysicalWorkObligationIdentity;
pub use placement::{RecordArtifactFile, RecordArtifactFileName, RecordFrameCoordinate};
pub use record_framing::{
    decode_data_frame_page_lsn, durable_artifact_checksum, durable_frame_seal,
    encode_data_frame_page_lsn, DurableFrameDenial, DurableFrameKind, PhysicalPageLsn,
    SealedDataFrame, UnsealedDataFrame, DURABLE_FRAME_HEADER_BYTES, FRAME_SCHEMA,
    STORE_FORMAT_VERSION,
};
pub use record_identity::PersistedRecordIdentity;
pub use recovery_projection::{
    decode_source_copy_publication, decode_source_copy_publication_with_storage,
    encode_source_copy_publication, is_source_copy_publication, BoundedDecodeStorage,
    DecodeStorageBudgetExceeded, PersistedBlobSemanticRecordBinding,
    PersistedDerivedDirectoryRecordBinding, PersistedDerivedDirectoryRetirement,
    PersistedExtentCopyRecipe, PersistedInlineSegmentAllocation, PersistedPhysicalRecoveryFrame,
    PersistedPhysicalRecoveryManifest, PersistedPhysicalRecoveryOperation,
    PersistedPhysicalRecoveryPayload, PersistedPhysicalRecoveryProjection,
    PersistedPhysicalRecoveryRootState, PersistedRecordAnchorAdvances,
    PersistedReleaseCustodyHeadEffectV1, PersistedReleaseHeadClaim, PersistedReleaseHeadTreeClaim,
    PersistedReleasedDirectoryReplacementV1, PersistedTerminalReleaseHeadRetirementV1,
    PhysicalRecoveryDecodeFailure, PhysicalRecoveryDecodeStorage,
    PhysicalRecoveryProjectionDecodeLimits, PhysicalRecoveryProjectionDenial, RedoMemberRecords,
    SourceCopyPublicationWireDenial, MAXIMUM_BATCH_RECORD_ANCHOR_ADVANCES,
};
pub use reference::{
    CheckpointAdjacencyPosture, CurrentRootManifestAdmission, PhysicalFutureChunkId,
    PhysicalFutureChunkReference, PhysicalReference, PhysicalReferenceAdmissionWitness,
    PhysicalReferenceAuthority, PhysicalReferenceAuthorityScope, PhysicalReferenceDenialKind,
    PhysicalReferenceKind, PhysicalReferenceScope, PhysicalReferenceValidationCounterSnapshot,
    PhysicalReferenceValidationDenial, PhysicalReferenceValidationWitness, PhysicalScopeFamily,
    RootManifestIntegrityPosture, RootPublicationValidationWitness, StalePhysicalReference,
};
pub use rewrite_redo::{
    PhysicalExtentArenaRewrite, PhysicalRewriteRedo, PhysicalRewriteRedoDenial, REWRITE_REDO_DOMAIN,
};
pub use root_selector::{
    DurableRootSelector, RootSelectorDecodeDenial, RootSelectorIdentity, RootSelectorRole,
    ROOT_SELECTOR_BYTES,
};
pub use tier_epoch_activation::{
    payload_is_tier_epoch_activation, tier_epoch_anchor, TierEpochActivationDenial,
    TierEpochActivationPhaseV1, TierEpochActivationV1, TIER_EPOCH_ACTIVATION_DOMAIN,
    TIER_EPOCH_ACTIVATION_WIRE_BYTES,
};
pub use wal_frame::WalSegmentIdentity;

#[path = "compile_fail/physical_format_compile_fail.rs"]
#[doc(hidden)]
pub mod physical_format_compile_fail;
