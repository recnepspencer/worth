use std::path::Path;

use sha2::{Digest, Sha256};
use worth_store_inspect::{
    observe_record_manifest, InspectionDenial, ManifestObservation, RecordManifestEvent,
    RecordManifestSelection, DEFAULT_MEMORY_MB,
};
use worth_store_physical_format::{
    CurrentPhysicalRecordPlacement, PhysicalRecordFormatDeclaration, RecordFreeSpaceManifestEntry,
    RecordSegmentPageManifestEntry,
};

#[derive(Debug)]
pub struct RecordTopology {
    pub manifest: ManifestObservation,
    placements: Vec<CurrentPhysicalRecordPlacement>,
    segment_pages: Vec<RecordSegmentPageManifestEntry>,
    free_space: Vec<RecordFreeSpaceManifestEntry>,
    payload_digest: [u8; 32],
}

impl RecordTopology {
    pub fn root_generation(&self) -> u64 {
        self.manifest.root.generation()
    }

    pub fn node_capacity(&self) -> u16 {
        self.manifest.root.node_capacity()
    }

    pub fn routing_level(&self) -> Option<u16> {
        self.manifest
            .root
            .routing_root()
            .map(|reference| reference.level())
    }

    pub fn manifest_blocks(&self) -> u64 {
        self.manifest.manifest_blocks
    }

    pub fn placements(&self) -> &[CurrentPhysicalRecordPlacement] {
        &self.placements
    }

    pub fn segment_pages(&self) -> &[RecordSegmentPageManifestEntry] {
        &self.segment_pages
    }

    pub fn free_space(&self) -> &[RecordFreeSpaceManifestEntry] {
        &self.free_space
    }

    pub fn payload_digest(&self) -> [u8; 32] {
        self.payload_digest
    }

    pub fn payload_bytes(&self) -> u64 {
        self.placements.iter().map(|row| row.payload_bytes()).sum()
    }
}

pub fn read_current_topology(
    path: &Path,
    format: PhysicalRecordFormatDeclaration,
) -> Result<RecordTopology, InspectionDenial> {
    read_topology(path, format, RecordManifestSelection::Current)
}

pub fn read_retained_topology(
    path: &Path,
    format: PhysicalRecordFormatDeclaration,
    generation: u64,
) -> Result<RecordTopology, InspectionDenial> {
    read_topology(path, format, RecordManifestSelection::Retained(generation))
}

fn read_topology(
    path: &Path,
    format: PhysicalRecordFormatDeclaration,
    selection: RecordManifestSelection,
) -> Result<RecordTopology, InspectionDenial> {
    let mut placements = Vec::new();
    let mut segment_pages = Vec::new();
    let mut free_space = Vec::new();
    let mut digest = Sha256::new();
    let manifest =
        observe_record_manifest(path, selection, DEFAULT_MEMORY_MB, |event| match event {
            RecordManifestEvent::Record(placement) => {
                digest.update(placement.payload_bytes().to_le_bytes());
                placements.push(placement);
            }
            RecordManifestEvent::Payload(bytes) => digest.update(bytes),
            RecordManifestEvent::SegmentPage(page) => segment_pages.push(page),
            RecordManifestEvent::FreeSpace(row) => free_space.push(row),
        })?;
    assert_eq!(manifest.format, format, "fixture record format");
    Ok(RecordTopology {
        manifest,
        placements,
        segment_pages,
        free_space,
        payload_digest: digest.finalize().into(),
    })
}
