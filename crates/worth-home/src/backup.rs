mod rows;
use super::inventory::{durable_main, recovery_lineage, Inventory};
use super::{blob_gc::Reachability, checkpoint, declarations::Declarations, Home};
use rows::{key_scope, rows};
use std::collections::BTreeMap;
use worth_id::HomeId;
use worth_relational::check_shape;
use worth_relational::{transplant, Pages};
use worth_relational::{
    ClusterSpec, RowKey, RowSpace, RowVersion, Scope, StoredCell, SystemCluster, PRESENCE,
};
use worth_relational::{CommitKind, CommitNode};
use worth_relational::{DbRoot, MAIN};
use worth_relational::{Error, Schema};
use worth_store::{
    BackupArchive, BackupCut, BackupReceipt, BackupRequest, BlobId, RamDisk, RamMedia,
    RecoveryLimits, Store, StoreConfig, VerifiedCheckpoint,
};
use worth_value::Value;

impl Home {
    /// Sample the contiguous end under the writer. Manifest waits and WAL
    /// maintenance run only after the writer has been released.
    pub fn shown_end(&self) -> Result<u64, Error> {
        let writer = self.writer()?;
        if self.lifecycle() == worth_relational::HomeLifecycle::Closed {
            return Err(Error::HomeClosed);
        }
        Ok(writer.shown.contiguous_end(self.last_lsn().get()))
    }

    fn recheck_export(&self, through: u64) -> Result<(), Error> {
        let writer = self.writer()?;
        if self.lifecycle() == worth_relational::HomeLifecycle::Closed {
            return Err(Error::HomeClosed);
        }
        if !writer.shown.shows_prefix(through) {
            return Err(worth_store::Error::OutsideCoverage.into());
        }
        Ok(())
    }

    pub(super) fn shown_range(&self, shown: u64) -> Result<worth_store::CoveredRange<'_>, Error> {
        let covered = self.store().covered_range(shown)?;
        self.recheck_export(covered.through())?;
        Ok(covered)
    }

    pub(super) fn available_range(&self) -> Result<Option<worth_store::CoveredRange<'_>>, Error> {
        let covered = self.store().try_covered_range(self.shown_end()?)?;
        if let Some(range) = &covered {
            self.recheck_export(range.through())?;
        }
        Ok(covered)
    }

    pub fn backup(
        &self,
        dst: &mut BackupArchive,
        request: BackupRequest,
        release: [u8; 32],
    ) -> Result<BackupReceipt, Error> {
        self.export(dst, request, release, Inventory::Backup, None)
    }

    pub fn start_archive(
        &self,
        dst: &mut BackupArchive,
        plan: worth_store::ArchivePlan,
        release: [u8; 32],
    ) -> Result<BackupReceipt, Error> {
        self.export(dst, plan.request, release, Inventory::Backup, Some(plan))
    }

    pub(super) fn export(
        &self,
        dst: &mut BackupArchive,
        request: BackupRequest,
        release: [u8; 32],
        mode: Inventory,
        start: Option<worth_store::ArchivePlan>,
    ) -> Result<BackupReceipt, Error> {
        self.shared
            .config
            .check_release(request.deployment, release)?;
        let lineage = recovery_lineage(self.store().home(), request.deployment);
        self.pinned_inventory(
            mode,
            start.map(|plan| (plan, lineage, release)),
            |published, _, readers, (main, incarnation)| {
                let store = self.store();
                let covered = if mode == Inventory::Replica {
                    self.available_range()?
                        .ok_or(worth_store::Error::OutsideCoverage)?
                } else {
                    self.shown_range(published.lsn)?
                };
                if published.lsn > covered.through() {
                    return Err(worth_store::Error::OutsideCoverage.into());
                }
                let cut = BackupCut {
                    home: store.home(),
                    lineage,
                    release,
                    declarations: self.shared.declarations.binding.layout,
                    generation: published.generation,
                    through: published.lsn,
                    epoch: store.epoch().get(),
                    incarnation,
                    authority_floor: published.authority_floor,
                    main: main.ok_or(Error::UnknownBranch(MAIN))?,
                };
                let mut parts = dst.begin(request)?;
                let top = transplant(
                    store.pages(),
                    published.pin.root(),
                    &mut BTreeMap::new(),
                    |body, links| Ok(parts.page(body, links)?),
                )?;
                for reader in readers {
                    parts.blob(reader)?;
                }
                Ok(parts.finish(&covered, cut, top)?)
            },
        )
    }
}

// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CheckpointReport {
    pub cut: BackupCut,
    pub pages: usize,
    pub blobs: usize,
    pub branches: usize,
    pub commits: usize,
    pub entries: u64,
    pub tags: u64,
    pub excluded_uploads: u64,
    pub excluded_finished: u64,
    pub attached_tickets: u64,
}

pub fn inspect_checkpoint(
    base: &VerifiedCheckpoint,
    home: HomeId,
    deployment: [u8; 32],
    release: [u8; 32],
    schema: &Schema,
    limits: RecoveryLimits,
) -> Result<CheckpointReport, Error> {
    Ok(load_base(base, home, deployment, release, schema, (limits, None))?.1)
}

pub(super) fn load_base(
    base: &VerifiedCheckpoint,
    home: HomeId,
    deployment: [u8; 32],
    release: [u8; 32],
    schema: &Schema,
    inspection: (RecoveryLimits, Option<worth_store::BlobReadView>),
) -> Result<(DbRoot, CheckpointReport), Error> {
    let (limits, blobs) = inspection;
    let cut = base.receipt().cut;
    let declarations = Declarations::installed(schema)?;
    if cut.home != home
        || cut.lineage != recovery_lineage(home, deployment)
        || cut.release != release
    {
        return Err(Error::Schema("incompatible backup release"));
    }
    let (scratch, _) = Store::open(RamMedia::new(&RamDisk::new()), StoreConfig::new(home))?;
    let top = base.rehydrate(scratch.pages(), limits)?;
    let pages = Pages::inspection(scratch.pages().clone(), limits.max_entries, blobs);
    let opened = checkpoint::open_manifest(&pages, top, &declarations, None)?;
    // Admission checks the installed schema. The receipt describes the
    // archived base, which may predate independent terminal writers.
    if cut.declarations != opened.declaration_digest() {
        return Err(Error::Corrupt("checkpoint cut mismatch"));
    }
    let (root, floor) = opened.into_root(&pages, home);
    if floor != cut.authority_floor
        || root.incarnation.get() != cut.incarnation
        || durable_main(&root)? != cut.main
    {
        return Err(Error::Corrupt("checkpoint cut mismatch"));
    }
    let reach = Reachability::backup(&root)?;
    if reach.retained.as_ref() != Some(base.blobs()) {
        return Err(Error::Corrupt("checkpoint retained blobs"));
    }
    check_structure(&root, schema, &reach, base.blobs())?;
    // Reduction roots acquire their concrete summary codec in check_slots.
    // Keep the audit active through that schema-bound traversal.
    let entries = pages.finish_inspection(limits.max_entries)?;
    let report = CheckpointReport {
        cut,
        pages: base.page_count(),
        blobs: base.blobs().len(),
        branches: root.branches.keys().count(),
        commits: root.graph.by_id.len(),
        entries,
        tags: reach.tags,
        excluded_uploads: reach.uploading,
        excluded_finished: reach.finished,
        attached_tickets: reach.attached,
    };
    Ok((root, report))
}

type Retained<'a> = Option<&'a BTreeMap<BlobId, u64>>;

fn commit(
    root: &DbRoot,
    ordinal: u64,
    node: &CommitNode,
    schema: &Schema,
    retained: Retained<'_>,
) -> Result<(), Error> {
    if ordinal != node.ordinal
        || root.graph.by_id.get(&node.id)?.map(|found| *found) != Some(ordinal)
        || (ordinal == 0) != node.parents.is_empty()
        || (ordinal == 0) != (node.kind == CommitKind::Root)
        || (ordinal == 0 && node.id != worth_relational::commit_id(&[], 0, &[]))
        || root.graph.generation_after(&node.parents)? != node.generation
    {
        return Err(Error::Corrupt("commit coordinates"));
    }
    for parent in &node.parents {
        if root.commit(*parent)?.ordinal >= ordinal {
            return Err(Error::Corrupt("commit parent order"));
        }
    }
    for write in node.writes.load()?.iter() {
        key_scope(&write.key, Scope::Branch)?;
        let stored = node.snapshot.rows.get(&write.key)?;
        if stored.is_some() != write.present {
            return Err(Error::Corrupt("commit write presence mismatch"));
        }
        if let Some(atom) = &stored {
            let expected: Vec<_> = atom.cell().held_blobs().copied().collect();
            if write.blobs != expected {
                return Err(Error::Corrupt("commit write blob mismatch"));
            }
        } else if !write.blobs.is_empty() {
            return Err(Error::Corrupt("deleted commit write holds blobs"));
        }
    }
    node.snapshot.indexes.check_slots(schema)?;
    rows(root, &node.snapshot.rows, Scope::Branch, schema, retained)
}

pub(super) fn check_structure(
    root: &DbRoot,
    schema: &Schema,
    reach: &Reachability,
    blobs: &BTreeMap<BlobId, u64>,
) -> Result<(), Error> {
    for (branch, derived) in root.derived.values().flat_map(|slot| slot.entries()) {
        if root.branches.get(branch).map(|reference| reference.head) != Some(derived.head()) {
            return Err(Error::Corrupt("derived branch head"));
        }
    }
    // Decoding a grant refuses any ability set it cannot hold whole.
    root.home_rows.inspect_grants(|_| Ok(()))?;
    rows(root, &root.home_rows, Scope::Home, schema, None)?;
    let graph = &root.graph;
    if graph.by_id.len() != graph.by_ordinal.len() {
        return Err(Error::Corrupt("commit index count"));
    }
    let mut result = Ok(());
    graph.by_ordinal.visit(
        ..,
        |_| true,
        |ordinal, node| {
            if result.is_ok() {
                let retained = reach.seen.contains(&node.id).then_some(blobs);
                result = commit(root, *ordinal, node, schema, retained);
            }
        },
    )?;
    result
}
