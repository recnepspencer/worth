use std::num::NonZeroU64;

use worth_store_physical_format::DurableArtifactFamilyId;

use crate::physical_runtime::{
    blob::read_selected_publication, layout::PhysicalLayoutAccess, AdmittedRecordPlacementPolicy,
    LayoutRebuildLimits, PhysicalIndexPointKey, PhysicalLayoutDenial, PhysicalMutationDeadline,
    ServingPhysicalRuntime,
};

use super::RecoveryFailureKind;

pub(super) enum CatalogState {
    Verified,
    NeedsRebuild,
}

pub(super) fn verify(
    runtime: &ServingPhysicalRuntime,
) -> Result<CatalogState, RecoveryFailureKind> {
    let generation = runtime
        .recovery_publication()
        .recovery_base()
        .0
        .generation();
    let refuse = |detail| RecoveryFailureKind::CorruptCheckpointOrManifest { generation, detail };
    let layouts = PhysicalLayoutAccess::from_serving(runtime)
        .map_err(|failure| refuse(format!("blob catalog directory: {failure:?}")))?;
    let tree = match layouts.btree(DurableArtifactFamilyId::BlobCatalog) {
        Ok(tree) => tree,
        Err(PhysicalLayoutDenial::IndexStaleRequiresRebuild { .. }) => {
            return Ok(CatalogState::NeedsRebuild);
        }
        Err(failure) => return Err(refuse(format!("blob catalog root: {failure:?}"))),
    };
    let reader = layouts.recovery_reader();
    let mut last = None;
    let mut found_latest = reader.selected_latest_blob_publication().is_none();
    // Each distinct catalog node is a selected inline record. The selected
    // record count also bounds the walk if bad links revisit a node.
    for entry in tree
        .recovery_scan(reader.selected_record_count())
        .map_err(|failure| refuse(format!("blob catalog scan: {failure:?}")))?
    {
        let entry = entry.map_err(|failure| refuse(format!("blob catalog scan: {failure:?}")))?;
        let publication = read_selected_publication(reader, entry.selected_record())
            .map_err(|failure| refuse(format!("blob catalog publication: {failure:?}")))?;
        let key = PhysicalIndexPointKey::selected_blob_catalog(
            runtime.store_identity(),
            publication.object(),
            publication.generation(),
        )
        .map_err(|failure| refuse(format!("blob catalog key: {failure:?}")))?;
        if publication.store() != runtime.store_identity().bytes()
            || key.canonical_bytes() != entry.canonical_key()
            || last.is_some_and(|last| last >= entry.canonical_key())
        {
            return Err(refuse(
                "blob catalog leaf does not bind its publication".into(),
            ));
        }
        found_latest |= reader
            .selected_latest_blob_publication()
            .is_some_and(|latest| latest.record() == entry.selected_record());
        last = Some(entry.canonical_key());
    }
    if !found_latest {
        return Err(refuse("blob catalog omits the latest publication".into()));
    }
    Ok(CatalogState::Verified)
}

pub(super) fn rebuild(
    runtime: &ServingPhysicalRuntime,
    placement: AdmittedRecordPlacementPolicy,
) -> Result<(), RecoveryFailureKind> {
    let selected = runtime.recovery_publication().recovery_base().0;
    let refuse = |detail| RecoveryFailureKind::CorruptCheckpointOrManifest {
        generation: selected.generation(),
        detail,
    };
    let records = NonZeroU64::new(selected.record_count())
        .ok_or_else(|| refuse("missing blob catalog source records".into()))?;
    let deadline = PhysicalMutationDeadline::after_milliseconds(30_000).expect("nonzero deadline");
    PhysicalLayoutAccess::from_serving(runtime)
        .map_err(|failure| refuse(format!("blob catalog directory: {failure:?}")))?
        .rebuild(
            DurableArtifactFamilyId::BlobCatalog,
            LayoutRebuildLimits::new(records, records),
            placement,
            deadline,
        )
        .map_err(|failure| refuse(format!("rebuild blob catalog: {failure:?}")))?;
    match verify(runtime)? {
        CatalogState::Verified => Ok(()),
        CatalogState::NeedsRebuild => {
            Err(refuse("blob catalog rebuild left a stale directory".into()))
        }
    }
}
