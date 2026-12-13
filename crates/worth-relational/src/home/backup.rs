mod rows;
use super::{blob_gc::Reachability, checkpoint, declarations::Declarations, Home};
use crate::commit::{DbRoot, MAIN};
use crate::constraints::check_shape;
use crate::git::{CommitKind, CommitNode, DurabilityPolicy};
use crate::pages::{transplant, Pages};
use crate::rows::{
    Cell, ClusterSpec, RowKey, RowSpace, RowVersion, Scope, SystemCluster, PRESENCE,
};
use crate::{Error, Schema};
use rows::{cell, key_scope, rows};
use std::collections::BTreeMap;
use std::sync::Arc;
use worth_id::{CommitId, Derivation, Domain, HomeId};
use worth_store::{
    BackupArchive, BackupCut, BackupReceipt, BackupRequest, BlobId, RamDisk, RamMedia,
    RecoveryLimits, RootPin, Store, StoreConfig, VerifiedCheckpoint,
};
use worth_value::Value;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Inventory {
    Trace,
    Backup,
    Replica,
}

pub(super) struct PublishedCut {
    pub lsn: u64,
    pub pin: Arc<RootPin>,
    pub generation: u64,
    pub authority_floor: i64,
}

pub(super) fn durable_main(root: &DbRoot) -> Result<CommitId, Error> {
    if root.branches.values().any(|branch| {
        branch.durability == DurabilityPolicy::MemoryOnly
            || branch.gesture.is_some()
            || branch.gesture_of.is_some()
    }) {
        return Err(Error::SpeculativeBranches);
    }
    Ok(root
        .branches
        .get(&MAIN)
        .ok_or(Error::UnknownBranch(MAIN))?
        .head)
}

pub fn recovery_release(name: &str, version: u16, deployment: [u8; 32]) -> [u8; 32] {
    Derivation::new(Domain::RecoveryBase)
        .framed(b"release")
        .fixed(&deployment)
        .framed(name.as_bytes())
        .fixed(&version.to_le_bytes())
        .finish()
}

pub fn recovery_lineage(home: HomeId, deployment: [u8; 32]) -> [u8; 32] {
    Derivation::new(Domain::RecoveryLineage)
        .fixed(&home.to_bytes())
        .fixed(&deployment)
        .finish()
}

impl Home {
    /// Sample the contiguous end under the writer. Manifest waits and WAL
    /// maintenance run only after the writer has been released.
    pub(super) fn shown_end(&self) -> Result<u64, Error> {
        let writer = self.writer()?;
        if self.lifecycle() == crate::HomeLifecycle::Closed {
            return Err(Error::HomeClosed);
        }
        Ok(writer.shown.contiguous_end(self.last_lsn().get()))
    }

    fn recheck_export(&self, through: u64) -> Result<(), Error> {
        let writer = self.writer()?;
        if self.lifecycle() == crate::HomeLifecycle::Closed {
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
                    declarations: self.shared.declarations.binding.1,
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
    inspection: (RecoveryLimits, Option<worth_store::BlobStore>),
) -> Result<(DbRoot, CheckpointReport), Error> {
    let (limits, blobs) = inspection;
    let cut = base.receipt().cut;
    let declarations = Declarations::installed(schema)?;
    if cut.home != home
        || cut.lineage != recovery_lineage(home, deployment)
        || cut.release != release
        || cut.declarations != declarations.binding.1
    {
        return Err(Error::Schema("incompatible backup release"));
    }
    let (scratch, _) = Store::open(RamMedia::new(&RamDisk::new()), StoreConfig::new(home))?;
    let top = base.rehydrate(scratch.pages(), limits)?;
    let pages = Pages::inspection(scratch.pages().clone(), limits.max_entries, blobs);
    let (root, floor) = checkpoint::load(&pages, home, &[top], declarations, None)?
        .ok_or(Error::Corrupt("missing checkpoint"))?;
    let entries = pages.finish_inspection(limits.max_entries)?;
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
        || (ordinal == 0 && node.id != crate::git::commit_id(&[], 0, &[]))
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
        if let Some(fields) = &write.after {
            cell(root, schema, &write.key, fields, retained)?;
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
    root.home_rows.inspect_grants(|grant| {
        crate::constraints::rights_of(grant.builtin, grant.custom).map(drop)
    })?;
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
