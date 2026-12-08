use std::num::NonZeroU64;

use worth_store_physical_format::DurableArtifactFamilyId;

use crate::physical_runtime::{
    blob::{catalog::verify_named_catalog, read_selected_publication},
    AdmittedRecordPlacementPolicy, BlobReadFailure, BlobReadOpenFailure, LayoutRebuildFailure,
    LayoutRebuildLimits, PhysicalIndexPointKey, PhysicalLayoutAccess, PhysicalLayoutDenial,
    PhysicalMutationDeadline, RecordReadDenial, ServingPhysicalRuntime,
};

use super::{
    RecoveryBlobCatalogReason as Blob, RecoveryCheckpointReason, RecoveryFailureKind,
    RecoveryPolicyDenial,
};

pub(super) enum CatalogState {
    Verified,
    NeedsRebuild,
}

#[cfg(test)]
impl ServingPhysicalRuntime {
    pub(super) fn layouts(&self) -> Result<PhysicalLayoutAccess<'_>, PhysicalLayoutDenial> {
        PhysicalLayoutAccess::from_serving(self)
    }
}

pub(super) fn verify(
    runtime: &ServingPhysicalRuntime,
) -> Result<CatalogState, RecoveryFailureKind> {
    let generation = runtime
        .recovery_publication()
        .recovery_base()
        .0
        .generation();
    let refuse = |reason| corrupt(generation, reason);
    let catalog = PhysicalLayoutAccess::from_serving(runtime)
        .map_err(|failure| layout_failure(generation, Blob::DirectoryRejected, failure))?;
    verify_named_catalog(catalog.recovery_reader()).map_err(|_| refuse(Blob::RootRejected))?;
    let tree = match catalog.btree(DurableArtifactFamilyId::BlobCatalog) {
        Ok(tree) => tree,
        Err(PhysicalLayoutDenial::IndexStaleRequiresRebuild { .. }) => {
            return Ok(CatalogState::NeedsRebuild);
        }
        Err(failure) => return Err(layout_failure(generation, Blob::RootRejected, failure)),
    };
    let reader = catalog.recovery_reader();
    let mut last = None;
    let latest = reader.selected_latest_blob_publication();
    let mut found_latest = latest.is_none();
    // Each distinct catalog node is a selected inline record. The selected
    // record count also bounds the walk if bad links revisit a node.
    for entry in tree
        .recovery_scan(reader.selected_record_count())
        .map_err(|failure| layout_failure(generation, Blob::ScanRejected, failure))?
    {
        let entry =
            entry.map_err(|failure| layout_failure(generation, Blob::ScanRejected, failure))?;
        if last.is_some_and(|last| last >= entry.canonical_key()) {
            return Err(refuse(Blob::LeafBindingMismatch));
        }
        last = Some(entry.canonical_key());
        let publication = match read_selected_publication(reader, entry.selected_record()) {
            Ok(publication) => publication,
            // A released drop can leave the derived leaf in the catalog.
            // Its authoritative route is gone, so it cannot serve a blob.
            Err(BlobReadOpenFailure::Read(BlobReadFailure::RecordRead(cause)))
                if latest.is_none_or(|tip| tip.record() != entry.selected_record())
                    && cause.denial() == RecordReadDenial::RecordNotFound =>
            {
                continue
            }
            Err(failure) => return Err(publication_failure(generation, failure)),
        };
        let key = PhysicalIndexPointKey::selected_blob_catalog(
            runtime.store_identity(),
            publication.object(),
            publication.generation(),
        )
        .map_err(|failure| refuse(Blob::InvalidKey(failure)))?;
        if publication.store() != runtime.store_identity().bytes()
            || key.canonical_bytes() != entry.canonical_key()
        {
            return Err(refuse(Blob::LeafBindingMismatch));
        }
        found_latest |= latest.is_some_and(|latest| latest.record() == entry.selected_record());
    }
    if !found_latest {
        return Err(refuse(Blob::LatestPublicationMissing));
    }
    Ok(CatalogState::Verified)
}

pub(super) fn rebuild(
    runtime: &ServingPhysicalRuntime,
    placement: AdmittedRecordPlacementPolicy,
) -> Result<(), RecoveryFailureKind> {
    let selected = runtime.recovery_publication().recovery_base().0;
    let generation = selected.generation();
    let refuse = |reason| corrupt(generation, reason);
    let records = NonZeroU64::new(selected.record_count())
        .ok_or_else(|| refuse(Blob::SourceRecordsMissing))?;
    let deadline = PhysicalMutationDeadline::after_milliseconds(30_000).expect("nonzero deadline");
    PhysicalLayoutAccess::from_serving(runtime)
        .map_err(|failure| layout_failure(generation, Blob::DirectoryRejected, failure))?
        .rebuild(
            DurableArtifactFamilyId::BlobCatalog,
            LayoutRebuildLimits::new(records, records),
            placement,
            deadline,
        )
        .map_err(|failure| rebuild_failure(generation, records.get(), failure))?;
    match verify(runtime)? {
        CatalogState::Verified => Ok(()),
        CatalogState::NeedsRebuild => Err(refuse(Blob::RebuildStillStale)),
    }
}

fn corrupt(generation: u64, reason: Blob) -> RecoveryFailureKind {
    RecoveryFailureKind::CorruptCheckpointOrManifest {
        generation,
        reason: RecoveryCheckpointReason::BlobCatalog(reason),
    }
}

fn layout_failure(
    generation: u64,
    stage: Blob,
    failure: PhysicalLayoutDenial,
) -> RecoveryFailureKind {
    use PhysicalLayoutDenial as Denial;
    match failure {
        Denial::ForeignStore => RecoveryFailureKind::StoreIdentityMismatch,
        Denial::RootProtection(denial) => {
            RecoveryFailureKind::PolicyDenied(RecoveryPolicyDenial::ReadProtection(denial))
        }
        Denial::ScanBudgetExhausted
        | Denial::ScanScratchUnavailable(_)
        | Denial::DirectoryRead(
            crate::physical_runtime::PhysicalLayoutPageReadFailure::Allocation(_)
            | crate::physical_runtime::PhysicalLayoutPageReadFailure::ScratchUnavailable,
        )
        | Denial::NodeRead(
            crate::physical_runtime::PhysicalLayoutPageReadFailure::Allocation(_)
            | crate::physical_runtime::PhysicalLayoutPageReadFailure::ScratchUnavailable,
        ) => RecoveryFailureKind::PolicyDenied(RecoveryPolicyDenial::BlobCatalogCapacity),
        Denial::NodeIntegrity(
            worth_store_physical_format::integrity::PhysicalIntegrityRejection::Unsupported(
                version,
            ),
        ) => super::refusal::unsupported(version.observed()),
        Denial::ServingRequiresInspection
        | Denial::UnregisteredFamily(_)
        | Denial::ShapeNotAdmitted(_)
        | Denial::InvalidPointKey(_)
        | Denial::IndexStaleRequiresRebuild { .. }
        | Denial::UnexpectedDirectoryWithoutPublication
        | Denial::DirectoryRead(_)
        | Denial::DirectoryDamaged(_)
        | Denial::DirectoryWatermarkMismatch
        | Denial::DedupeQuarantinePending { .. }
        | Denial::NodeRead(_)
        | Denial::NodeIntegrity(_)
        | Denial::NodeFamilyMismatch
        | Denial::TreeTopologyDamaged
        | Denial::TreeDepthExceeded
        | Denial::MalformedLeafValue => corrupt(generation, stage),
    }
}

fn publication_failure(generation: u64, failure: BlobReadOpenFailure) -> RecoveryFailureKind {
    match failure {
        BlobReadOpenFailure::ForeignStore => RecoveryFailureKind::StoreIdentityMismatch,
        BlobReadOpenFailure::RootProtection(denial) => {
            RecoveryFailureKind::PolicyDenied(RecoveryPolicyDenial::ReadProtection(denial))
        }
        BlobReadOpenFailure::Allocation(_)
        | BlobReadOpenFailure::ScratchUnavailable
        | BlobReadOpenFailure::ScanBoundExhausted => {
            RecoveryFailureKind::PolicyDenied(RecoveryPolicyDenial::BlobCatalogCapacity)
        }
        BlobReadOpenFailure::Layout(denial) => {
            layout_failure(generation, Blob::PublicationRejected, denial)
        }
        BlobReadOpenFailure::PublicationDamaged(denial) => {
            corrupt(generation, Blob::PublicationDamaged(denial))
        }
        BlobReadOpenFailure::InvalidRequestedIdentity
        | BlobReadOpenFailure::ScopeMismatch
        | BlobReadOpenFailure::InvalidPointKey(_)
        | BlobReadOpenFailure::Scan(_)
        | BlobReadOpenFailure::PublicationNotFound
        | BlobReadOpenFailure::ConflictingPublication
        | BlobReadOpenFailure::RangeOutOfBounds
        | BlobReadOpenFailure::Read(_) => corrupt(generation, Blob::PublicationRejected),
    }
}

fn rebuild_failure(
    generation: u64,
    cap: u64,
    failure: LayoutRebuildFailure,
) -> RecoveryFailureKind {
    use LayoutRebuildFailure as Failure;
    match failure {
        Failure::ForeignStore => RecoveryFailureKind::StoreIdentityMismatch,
        Failure::RootProtection(denial) => {
            RecoveryFailureKind::PolicyDenied(RecoveryPolicyDenial::ReadProtection(denial))
        }
        Failure::SelectedBoundExhausted | Failure::ControlBoundExhausted => {
            RecoveryFailureKind::ResourceLimitExceeded {
                limit: "blob catalog rebuild records",
                observed: cap.saturating_add(1),
                cap,
            }
        }
        Failure::TraversalBoundExhausted | Failure::Allocation(_) | Failure::ScratchUnavailable => {
            RecoveryFailureKind::PolicyDenied(RecoveryPolicyDenial::BlobCatalogCapacity)
        }
        Failure::LayoutPoint(denial) => layout_failure(generation, Blob::RebuildRejected, denial),
        Failure::LayoutRead(
            crate::physical_runtime::PhysicalLayoutPageReadFailure::Allocation(_)
            | crate::physical_runtime::PhysicalLayoutPageReadFailure::ScratchUnavailable,
        ) => RecoveryFailureKind::PolicyDenied(RecoveryPolicyDenial::BlobCatalogCapacity),
        Failure::Scan(_)
        | Failure::InvalidSelectedIdentity
        | Failure::MalformedSelectedBlob(_)
        | Failure::ConflictingSession
        | Failure::ConflictingReuseOrdinal
        | Failure::QuarantineAuthorityDamaged
        | Failure::PublicationWithoutDeclaration
        | Failure::LatestPublicationMissing
        | Failure::AuthorityRead(_)
        | Failure::AuthorityStream(_)
        | Failure::TreeDamaged
        | Failure::ChunkDamaged
        | Failure::ReuseAuthority(_)
        | Failure::ReuseSourceNotSelected
        | Failure::ReuseClaimNotSelected
        | Failure::LogicalDigestMismatch
        | Failure::DeferredBlobAuthority
        | Failure::NoSelectedPublication
        | Failure::ConcurrentAuthorityAdvance
        | Failure::InvalidCatalogKey(_)
        | Failure::LayoutRead(_)
        | Failure::LayoutMutation(_)
        | Failure::InvalidDerivedLocator
        | Failure::DirectoryFormat(_)
        | Failure::DirectoryAppend(_)
        | Failure::UnregisteredFamily(_) => corrupt(generation, Blob::RebuildRejected),
    }
}
