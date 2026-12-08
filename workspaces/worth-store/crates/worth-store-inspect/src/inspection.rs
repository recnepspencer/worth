use std::path::Path;

use serde::Serialize;
use worth_store_physical_format::{
    CurrentPhysicalRecordPlacement, DurablePhysicalRootManifest, PersistedRecordIdentity,
    PhysicalRecordFormatDeclaration, STORE_FORMAT_VERSION,
};

use crate::{
    media::{Media, MediaSnapshot},
    records::Records,
    root::SelectedRoot,
    wal, ArenaRangeSummary, BlobEntry, BlobSelection, BlobSummary, InspectionDenial as Denial,
    RootSelectors, WalInventory,
};

pub const DEFAULT_MEMORY_MB: usize = 64;
const MIB: usize = 1024 * 1024;

/// A handle to a closed Store directory. All media permissions are read-only.
pub struct StoreInspection {
    media: Media,
    snapshot: MediaSnapshot,
    pub(crate) root: SelectedRoot,
    pub(crate) wal: WalInventory,
    budget: usize,
}

#[derive(Debug, Serialize)]
pub struct StoreInventory<'inspection> {
    pub format_version: u16,
    pub page_bytes: u32,
    pub root_generation: u64,
    pub selected_records: u64,
    pub selectors: &'inspection RootSelectors,
    pub wal: &'inspection WalInventory,
    pub blobs: BlobSummary,
}

#[derive(Debug, Serialize)]
pub struct RecoveryDryRun<'inspection> {
    pub store_identity: [u8; 16],
    pub root_generation: u64,
    pub previous_root_generation: Option<u64>,
    pub sealed_wal: &'inspection WalInventory,
    pub arena_ranges: ArenaRangeSummary,
    pub would_discard_tail_bytes: u64,
    pub bytes_written: u64,
}

#[derive(Debug)]
pub struct InspectedRecord {
    pub placement: CurrentPhysicalRecordPlacement,
    pub bytes: Vec<u8>,
}

impl StoreInspection {
    pub fn open(path: &Path, max_memory_mb: usize) -> Result<Self, Denial> {
        let budget = memory_budget(max_memory_mb)?;
        let media = Media::open(path)?;
        let snapshot = MediaSnapshot::capture(&media)?;
        // Scan WAL before requiring a bootstrap catalog so a retired WAL-only
        // directory receives the format refusal from the WAL codec.
        let wal = wal::scan(&media, budget / 4)?;
        let root = SelectedRoot::read(&media)?;
        if (root.format.page_size().bytes() as usize).saturating_mul(8) > budget {
            return Err(Denial::memory("page_decoder"));
        }
        let inspection = Self {
            media,
            snapshot,
            root,
            wal,
            budget,
        };
        inspection.require_unchanged()?;
        Ok(inspection)
    }

    pub fn inspect(&self) -> Result<StoreInventory<'_>, Denial> {
        let blobs = self.blobs(&BlobSelection::default(), false, |_| Ok(()))?;
        Ok(StoreInventory {
            format_version: STORE_FORMAT_VERSION,
            page_bytes: self.root.format.page_size().bytes(),
            root_generation: self.root.manifest.generation(),
            selected_records: self.root.manifest.record_count(),
            selectors: &self.root.selectors,
            wal: &self.wal,
            blobs,
        })
    }

    pub fn blobs(
        &self,
        selection: &BlobSelection,
        verify_chunks: bool,
        emit: impl FnMut(BlobEntry) -> Result<(), Denial>,
    ) -> Result<BlobSummary, Denial> {
        let summary = self.records().list_blobs(selection, verify_chunks, emit)?;
        self.require_unchanged()?;
        Ok(summary)
    }

    pub fn recover_dry_run(&self) -> Result<RecoveryDryRun<'_>, Denial> {
        let records = self.records();
        let arena_ranges = records.verify_arena_ranges()?;
        records.verify_membership()?;
        records.visit_routes(&mut |placement| records.visit_payload(placement, &mut |_| Ok(())))?;
        self.require_unchanged()?;
        Ok(RecoveryDryRun {
            store_identity: self.root.store.bytes(),
            root_generation: self.root.manifest.generation(),
            previous_root_generation: self.root.selectors.previous_generation,
            sealed_wal: &self.wal,
            arena_ranges,
            would_discard_tail_bytes: self.wal.incomplete_tail_bytes,
            bytes_written: 0,
        })
    }

    /// Reports each selected route's own integrity result, including the route
    /// when its payload cannot be read. A routing or media failure stops the scan.
    pub fn visit_record_checks(
        &self,
        mut observe: impl FnMut(CurrentPhysicalRecordPlacement, Result<(), Denial>),
    ) -> Result<(), Denial> {
        let records = self.records();
        records.visit_routes(&mut |placement| {
            let result = records.verify_record(placement);
            if let Err(error) = &result
                && matches!(
                    error.kind(),
                    crate::InspectionDenialKind::MediaChanged
                        | crate::InspectionDenialKind::UntrustedMedia
                )
            {
                return result;
            }
            observe(placement, result);
            Ok(())
        })?;
        self.require_unchanged()
    }

    pub const fn record_format(&self) -> PhysicalRecordFormatDeclaration {
        self.root.format
    }

    pub const fn root_manifest(&self) -> &DurablePhysicalRootManifest {
        &self.root.manifest
    }

    pub fn read_record(
        &self,
        record: PersistedRecordIdentity,
    ) -> Result<Option<InspectedRecord>, Denial> {
        let records = self.records();
        let found = if let Some(placement) = records.lookup(record)? {
            let bytes = records.read_placement(placement)?;
            records.validate_payload(placement, &bytes)?;
            Some(InspectedRecord { placement, bytes })
        } else {
            None
        };
        self.require_unchanged()?;
        Ok(found)
    }

    pub(crate) fn require_unchanged(&self) -> Result<(), Denial> {
        self.media.require_unchanged(self.snapshot)
    }

    pub(crate) const fn records(&self) -> Records<'_> {
        Records::new(&self.media, &self.root, self.budget)
    }

    pub(crate) const fn snapshot(&self) -> [u8; 32] {
        self.snapshot.bytes()
    }
}

pub(crate) fn memory_budget(max_memory_mb: usize) -> Result<usize, Denial> {
    max_memory_mb
        .checked_mul(MIB)
        .filter(|bytes| *bytes != 0)
        .ok_or_else(|| Denial::memory("inspection"))
}
