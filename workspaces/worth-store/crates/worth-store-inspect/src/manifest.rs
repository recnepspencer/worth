use std::path::Path;

use worth_store_physical_format::{
    store_namespace::StableStoreIdentity, CurrentPhysicalRecordPlacement,
    DurablePhysicalRootManifest, PhysicalRecordFormatDeclaration, RecordFreeSpaceManifestEntry,
    RecordSegmentPageManifestEntry,
};

use crate::{
    inspection::memory_budget,
    media::{Media, MediaSnapshot},
    records::Records,
    root::{read_manifest, SelectedRoot},
    InspectionDenial as Denial, InspectionDenialKind as Kind,
};

#[derive(Debug, Clone, Copy)]
pub enum RecordManifestSelection {
    Current,
    Retained(u64),
}

#[derive(Debug)]
pub enum RecordManifestEvent<'bytes> {
    SegmentPage(RecordSegmentPageManifestEntry),
    FreeSpace(RecordFreeSpaceManifestEntry),
    Record(CurrentPhysicalRecordPlacement),
    Payload(&'bytes [u8]),
}

#[derive(Debug)]
pub struct ManifestObservation {
    pub store: StableStoreIdentity,
    pub format: PhysicalRecordFormatDeclaration,
    pub root: DurablePhysicalRootManifest,
    pub manifest_blocks: u64,
}

/// Reads one physical record manifest and streams its selected artifacts.
/// A record event precedes the decoded payload chunks for that record. The
/// chunks are raw data, so callers control where they are sent.
pub fn observe_record_manifest(
    path: &Path,
    selection: RecordManifestSelection,
    max_memory_mb: usize,
    mut observe: impl FnMut(RecordManifestEvent<'_>),
) -> Result<ManifestObservation, Denial> {
    let budget = memory_budget(max_memory_mb)?;
    let media = Media::open(path)?;
    let snapshot = MediaSnapshot::capture(&media)?;
    let mut root = SelectedRoot::read(&media)?;
    if let RecordManifestSelection::Retained(generation) = selection {
        if generation >= root.manifest.generation() {
            return Err(Denial::new(Kind::InvalidManifestSelection, "root_manifest"));
        }
        root.manifest = read_manifest(&media, root.format, generation)?;
    }
    let records = Records::new(&media, &root, budget);
    let free_blocks = records.visit_free_space(&mut |entry| {
        observe(RecordManifestEvent::FreeSpace(entry));
        Ok(())
    })?;
    let segment_blocks = records.visit_segment_pages(&mut |entry| {
        observe(RecordManifestEvent::SegmentPage(entry));
        Ok(())
    })?;
    let route_blocks = records.visit_routes(&mut |placement| {
        observe(RecordManifestEvent::Record(placement));
        records.visit_payload(placement, &mut |bytes| {
            observe(RecordManifestEvent::Payload(bytes));
            Ok(())
        })
    })?;
    media.require_unchanged(snapshot)?;
    Ok(ManifestObservation {
        store: root.store,
        format: root.format,
        root: root.manifest,
        manifest_blocks: free_blocks + segment_blocks + route_blocks,
    })
}
