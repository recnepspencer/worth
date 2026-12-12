//! Reachability belongs to the spine. Trace each retained commit's
//! writes once, regardless of how many forks share it. The genesis is
//! empty, so the union of those writes covers every historical snapshot,
//! including materialized producer outputs. Home rows never rewind.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_id::CommitId;
use worth_store::{BlobId, BlobReader, BlobStore, ReclaimLimits, ReclaimReport, RootPin};
use worth_value::Value;

use super::backup::{durable_main, PublishedCut};
use super::Home;
use crate::commit::{DbRoot, LoggedDelta, RootDelta, Staged, Step};
use crate::effects::EffectPayload;
use crate::lifecycle::{admit, CheckpointOp, PinSnapshotOp, Role};
use crate::rows::{CustodyRow, RowKey, Scope, SystemCluster, TagRow};
use crate::Error;

/// One visited set for the root and any additional commits needed by GC.
#[derive(Default)]
pub(super) struct Reachability {
    live: BTreeSet<BlobId>,
    pub(super) seen: BTreeSet<CommitId>,
    tips: Vec<CommitId>,
    pub(super) retained: Option<BTreeMap<BlobId, u64>>,
    pub(super) uploading: u64,
    pub(super) finished: u64,
    pub(super) attached: u64,
    pub(super) tags: u64,
}

impl Reachability {
    fn mark(&mut self, fields: &[Value]) -> Result<(), Error> {
        for field in fields {
            if let Value::Blob(blob) = field {
                let id = BlobId::from_bytes(blob.chunk_root());
                self.live.insert(id);
                if let Some(retained) = &mut self.retained {
                    let length = retained.entry(id).or_insert(blob.length());
                    if *length != blob.length() {
                        return Err(Error::Corrupt("conflicting retained blob lengths"));
                    }
                }
            }
        }
        Ok(())
    }

    fn home_row(&mut self, key: &RowKey, fields: &[Value]) -> Result<(), Error> {
        if key.cluster() == SystemCluster::Tags.id() {
            self.tags += 1;
            self.tips.push(TagRow::decode(fields)?.commit);
        } else if self.retained.is_some() && key.cluster() == SystemCluster::BlobCustody.id() {
            match CustodyRow::decode(fields)? {
                CustodyRow::Uploading(_) => self.uploading += 1,
                CustodyRow::Finished(..) => self.finished += 1,
                CustodyRow::Attached(_) => self.attached += 1,
            }
        } else {
            self.mark(fields)?;
        }
        Ok(())
    }

    /// Keep every reference recovery can encounter, including writes
    /// replaced again before the current root became visible.
    fn staged(&mut self, staged: &Staged) -> Result<(), Error> {
        // Commits and head moves name the exact history to walk, even
        // when the branch itself is deleted later in the same suffix.
        self.tips.extend(staged.commit);
        for step in &staged.steps {
            if let Step::Home {
                writes, effects, ..
            } = step
            {
                self.home_writes(writes, effects)?;
            }
        }
        Ok(())
    }

    fn branch_writes(&mut self, writes: &[crate::rows::LoggedWrite]) -> Result<(), Error> {
        for write in writes {
            if let Some(fields) = &write.after {
                self.mark(fields)?;
            }
        }
        Ok(())
    }

    fn home_writes(
        &mut self,
        writes: &[crate::rows::LoggedWrite],
        effects: &[crate::effects::EffectIntent],
    ) -> Result<(), Error> {
        for write in writes {
            if let Some(fields) = &write.after {
                self.home_row(&write.key, fields)?;
            }
        }
        for effect in effects {
            if let EffectPayload::Blob(blob) = effect.payload {
                self.mark(&[Value::blob(blob)])?;
            }
        }

        Ok(())
    }

    // WAL selection, publication charging and restart reconstruction all
    // visit the original writes, including objects absent from the final head.
    pub(super) fn suffix(
        root: &DbRoot,
        delta: &RootDelta,
    ) -> Result<worth_store::BlobCharges, Error> {
        let mut reach = Self::direct(delta)?;
        reach.walk(root)?;
        Ok(reach.retained.unwrap_or_default())
    }

    pub(super) fn direct(delta: &RootDelta) -> Result<Self, Error> {
        let mut reach = Self {
            retained: Some(BTreeMap::new()),
            ..Self::default()
        };
        match delta {
            RootDelta::Commit(commit, _) => {
                reach.branch_writes(&commit.writes)?;
                reach.home_writes(&commit.home, &commit.effects)?;
            }
            RootDelta::Move { home, effects, .. }
            | RootDelta::Home {
                writes: home,
                effects,
            } => reach.home_writes(home, effects)?,
            RootDelta::Fork { home, .. } | RootDelta::Delete { home, .. } => {
                reach.home_writes(home, &[])?
            }
            RootDelta::Incarnation { .. } => {}
        }
        Ok(reach)
    }

    pub(super) fn logged(bytes: &[u8]) -> Result<LoggedDelta, Error> {
        let logged: LoggedDelta =
            worth_value::decode_admitted(bytes, worth_value::DecodeBudget::STORED)?;
        if worth_value::encode_column(&logged)?.into_vec() != bytes {
            return Err(Error::Corrupt("noncanonical WAL delta"));
        }
        Ok(logged)
    }

    pub(super) fn check_tag(
        root: &DbRoot,
        commit: CommitId,
        blobs: &BlobStore,
    ) -> Result<(), Error> {
        let mut reach = Self {
            tips: vec![commit],
            retained: Some(BTreeMap::new()),
            ..Self::default()
        };
        reach.walk(root)?;
        for (id, len) in reach.retained.unwrap_or_default() {
            if blobs.reader(id)?.len() != len {
                return Err(Error::Corrupt("tag blob length"));
            }
        }
        Ok(())
    }

    fn walk(&mut self, root: &DbRoot) -> Result<(), Error> {
        while let Some(id) = self.tips.pop() {
            if !self.seen.insert(id) {
                continue;
            }
            let node = root.commit(id)?;
            self.tips.extend(&node.parents);
            self.branch_writes(node.writes.load()?.as_slice())?;
        }
        Ok(())
    }

    fn trace(root: &DbRoot) -> Result<Self, Error> {
        Self::default().collect(root)
    }

    pub(super) fn backup(root: &DbRoot) -> Result<Self, Error> {
        Self {
            retained: Some(BTreeMap::new()),
            ..Self::default()
        }
        .collect(root)
    }

    fn collect(self, root: &DbRoot) -> Result<Self, Error> {
        let mut reach = self;
        for branch in root.branches.values() {
            reach.tips.push(branch.head);
            reach.tips.extend(branch.redo_tip);
        }
        let mut decoded = Ok(());
        root.home_rows.tree().visit(
            ..,
            |_| true,
            |key, row| {
                if decoded.is_ok()
                    && let Some(fields) = row.cell_of(key.aspect())
                {
                    decoded = reach.home_row(key, fields);
                }
            },
        )?;
        decoded?;
        reach.walk(root)?;
        Ok(reach)
    }
}

impl Home {
    /// Publish a checkpoint and lend its LSN, pinned manifest and exact
    /// retained blob and commit IDs. Reader pins and later WAL entries
    /// belong only to GC. Writers and checkpoints continue during `read`.
    pub fn with_checkpoint_inventory<R>(
        &self,
        read: impl FnOnce(u64, &RootPin, &BTreeSet<BlobId>, &BTreeSet<CommitId>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        self.pinned_inventory(None, None, None, |cut, reach, _, _, _| {
            read(cut.lsn, &cut.pin, &reach.live, &reach.seen)
        })
    }

    pub(super) fn pinned_inventory<R>(
        &self,
        mut dst: Option<&mut worth_store::BackupArchive>,
        rotate: Option<worth_store::RecoveryLimits>,
        archive: Option<(worth_store::ArchivePlan, [u8; 32], [u8; 32])>,
        read: impl FnOnce(
            PublishedCut,
            Reachability,
            Vec<BlobReader>,
            (Option<CommitId>, u64),
            Option<&mut worth_store::BackupArchive>,
        ) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let pass = admit::<PinSnapshotOp>(&self.shared.admission)?;
        let _held = self.hold(&pass, Role::PinnedSnapshot)?;
        let guard = self.checkpoint_guard()?;
        let backup = dst.is_some();
        let writer =
            self.capture_writer(dst.as_deref_mut().filter(|_| rotate.is_some()), rotate)?;
        pass.recheck(&self.shared.admission)?;
        let main = backup.then(|| durable_main(&writer.root)).transpose()?;
        let incarnation = writer.root.incarnation.get();
        let (cut, reach) = self.checkpoint_locked(
            writer,
            archive
                .map(|(plan, lineage, release)| {
                    self.store().prepare_archive(plan, lineage, release)
                })
                .transpose()?,
            if backup {
                Reachability::backup
            } else {
                Reachability::trace
            },
            |checkpoint, reach, _, _| Ok((checkpoint, reach)),
        )?;
        let mut readers = Vec::new();
        for id in &reach.live {
            let reader = self.store().blobs().reader(*id)?;
            if reach
                .retained
                .as_ref()
                .is_some_and(|refs| refs.get(id) != Some(&reader.len()))
            {
                return Err(Error::Corrupt("retained blob length"));
            }
            readers.push(reader);
        }
        drop(guard);
        read(cut, reach, readers, (main, incarnation), dst)
    }

    /// Retire one batch of expired uploads, then collect against a durable
    /// cut. Recovery must never replay an extractor against a blob already
    /// collected because a later WAL entry removed its last branch.
    pub fn reclaim_blobs(&self, limits: ReclaimLimits) -> Result<ReclaimReport, Error> {
        self.reclaim_with_archive(limits, None)
    }

    pub fn reclaim_with_archive(
        &self,
        limits: ReclaimLimits,
        dst: Option<&mut worth_store::BackupArchive>,
    ) -> Result<ReclaimReport, Error> {
        let pass = admit::<CheckpointOp>(&self.shared.admission)?;
        if dst.is_none() {
            self.store().check_checkpoint(self.store().last_lsn())?;
        }
        let more = self.expire_uploads()?;
        let _one = self.checkpoint_guard()?;
        pass.recheck(&self.shared.admission)?;
        let writer = self.capture_writer(dst, None)?;
        let root = self.root()?;
        let snapshots = self.shared.pins.retained()?;
        let pending: Vec<_> = writer.shown.pending().cloned().collect();
        self.checkpoint_locked(
            writer,
            None,
            |cut| {
                let mut reach = Reachability::trace(&root)?;
                reach
                    .tips
                    .extend(snapshots.iter().filter_map(|pin| pin.commit));
                let records = RowKey::cluster_range(Scope::Home, SystemCluster::Records.id());
                // Pins are registered in snapshot order. Skip the current
                // root and repeated registrations of the same record tree.
                let mut previous = &root;
                for pinned in snapshots.iter().filter_map(|pin| pin.records.as_ref()) {
                    if Arc::ptr_eq(pinned, &root) || Arc::ptr_eq(pinned, previous) {
                        continue;
                    }
                    let mut marked = Ok(());
                    pinned.home_rows.scan(&records, |_, row| {
                        if marked.is_ok() {
                            marked = reach.mark(row.cell());
                        }
                    })?;
                    marked?;
                    previous = pinned;
                }
                for staged in &pending {
                    reach.staged(staged)?;
                }
                reach.walk(cut)?;
                Ok(reach)
            },
            |_, mut reach, latest, suffix| {
                pass.recheck(&self.shared.admission)?;
                for (staged, _) in suffix {
                    reach.staged(staged)?;
                }
                // Only the respliced graph includes the suffix's commits.
                reach.walk(latest)?;
                let ids: Vec<_> = reach.live.into_iter().collect();
                let mut report = self.store().blobs().reclaim_within_budget(&ids, limits)?;
                report.more_remaining |= more;
                Ok(report)
            },
        )
    }
}

/// A separate environment has its own media. Transfer retained content
/// through verified readers, never staging tickets or abandoned uploads.
pub(super) fn seed_blobs(root: &DbRoot, from: &BlobStore, to: &BlobStore) -> Result<(), Error> {
    for id in Reachability::trace(root)?.live {
        let reader = from.reader(id)?;
        let mut writer = to.writer()?;
        reader.visit_chunks(|chunk| writer.push(chunk))?;
        if writer.commit()? != id {
            return Err(Error::Corrupt("forked blob digest"));
        }
    }
    Ok(())
}
