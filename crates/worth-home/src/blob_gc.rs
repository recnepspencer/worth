//! Reachability belongs to the spine. Trace each retained commit's
//! writes and settled replacements once, regardless of how many forks
//! share it. The genesis is empty, so the union of those covers every
//! historical snapshot: its rows, materialized producer outputs included,
//! and the settled records no row materializes. Each branch head's own
//! settled records are traced where they stand. Home rows never rewind.
//! A blob is held by an explicit blob field or by a spilled one alike.

mod reclaim;

pub(crate) use reclaim::Settled;

use std::collections::{BTreeMap, BTreeSet};

use worth_id::CommitId;
use worth_store::{BlobId, BlobReader, BlobStore, RootPin};
use worth_value::BlobRef;

use super::inventory::{durable_main, Inventory, PublishedCut};
use super::Home;
use crate::Error;
use worth_relational::{admit, PinSnapshotOp, Role};
use worth_relational::{CustodyRow, RowKey, StoredCell, SystemCluster, TagRow};
use worth_relational::{DbRoot, LoggedDelta, RootDelta, Staged, Step};

/// One Home collection pass, including the custody rows it retired.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlobReclamation {
    /// Deletions and whether either collection or upload expiry has more work.
    pub report: worth_store::ReclaimReport,
    pub uploads_retired: usize,
}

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
    fn mark<'a>(&mut self, blobs: impl IntoIterator<Item = &'a BlobRef>) -> Result<(), Error> {
        for blob in blobs {
            let id = BlobId::from_bytes(blob.chunk_root());
            self.live.insert(id);
            if let Some(retained) = &mut self.retained {
                let length = retained.entry(id).or_insert(blob.length());
                if *length != blob.length() {
                    return Err(Error::Corrupt("conflicting retained blob lengths"));
                }
            }
        }
        Ok(())
    }

    /// The settled records of one branch head, live or checkpointed.
    fn derived(&mut self, head: &worth_relational::BranchDerived) -> Result<(), Error> {
        let mut held = Vec::new();
        head.held_blobs(|blob| held.push(*blob))?;
        self.mark(&held)
    }

    fn home_row(&mut self, key: &RowKey, fields: &StoredCell) -> Result<(), Error> {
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
            self.mark(fields.held_blobs())?;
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
            match step {
                Step::Home {
                    writes, effects, ..
                } => self.home_writes(writes, effects)?,
                Step::Derived(_, Some(head)) => self.derived(head)?,
                // What a branch holds is reached through `commit` above.
                Step::DropPlane(_)
                | Step::Graph(_)
                | Step::Ref(..)
                | Step::Derived(_, None)
                | Step::Fork(..)
                | Step::Incarnation(_) => {}
            }
        }
        Ok(())
    }

    fn commit_writes(&mut self, writes: &[worth_relational::CommitWrite]) -> Result<(), Error> {
        self.mark(writes.iter().flat_map(|write| write.held_blobs()))
    }

    fn branch_writes(&mut self, writes: &[worth_relational::LoggedWrite]) -> Result<(), Error> {
        self.mark(writes.iter().flat_map(|write| write.held_blobs()))
    }

    fn home_writes(
        &mut self,
        writes: &[worth_relational::LoggedWrite],
        effects: &[worth_relational::EffectIntent],
    ) -> Result<(), Error> {
        for write in writes {
            if let Some(fields) = &write.after {
                self.home_row(&write.key, fields)?;
            }
        }
        // The blob of a payload its ledger row spills, as of a sent one.
        for effect in effects {
            self.mark(&effect.payload.held_blobs())?;
        }
        Ok(())
    }

    // WAL selection, publication charging and restart reconstruction all
    // visit the original writes, including objects absent from the final head.
    pub(super) fn suffix(
        root: &DbRoot,
        delta: &RootDelta,
    ) -> Result<worth_store::BlobCharges, Error> {
        Self::direct(delta)?.charges(root)
    }

    /// Every blob the change behind this [`Self::direct`] keeps, with its
    /// length, once that change is spliced into `root`.
    pub(super) fn charges(mut self, root: &DbRoot) -> Result<worth_store::BlobCharges, Error> {
        self.walk(root)?;
        Ok(self.retained.unwrap_or_default())
    }

    /// What `delta` names itself. A publication takes it from the change
    /// before encoding it; recovery takes it from the logged record.
    pub(super) fn direct(delta: &RootDelta) -> Result<Self, Error> {
        let mut reach = Self {
            retained: Some(BTreeMap::new()),
            ..Self::default()
        };
        if let Some(commit) = delta.commit() {
            reach.branch_writes(&commit.writes)?;
            reach.home_writes(&commit.home, &commit.effects)?;
        }
        if let RootDelta::Transaction {
            writes, effects, ..
        } = delta
        {
            reach.home_writes(writes, effects)?;
        }
        reach.mark(delta.settled_blobs())?;
        Ok(reach)
    }

    pub(super) fn logged(bytes: &[u8]) -> Result<LoggedDelta, Error> {
        Ok(LoggedDelta::from_record(bytes)?)
    }

    fn walk(&mut self, root: &DbRoot) -> Result<(), Error> {
        while let Some(id) = self.tips.pop() {
            if !self.seen.insert(id) {
                continue;
            }
            let node = root.commit(id)?;
            self.tips.extend(&node.parents);
            self.commit_writes(node.writes.load()?.as_slice())?;
            if let Some(settled) = &node.derived_delta {
                self.mark(settled.load()?.held_blobs())?;
            }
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
        for (_, head) in root.derived.values().flat_map(|slot| slot.entries()) {
            reach.derived(head)?;
        }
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
        self.pinned_inventory(Inventory::Trace, None, |cut, reach, _, _| {
            read(cut.lsn, &cut.pin, &reach.live, &reach.seen)
        })
    }

    pub(super) fn pinned_inventory<R>(
        &self,
        mode: Inventory,
        archive: Option<(worth_store::ArchivePlan, [u8; 32], [u8; 32])>,
        read: impl FnOnce(
            PublishedCut,
            Reachability,
            Vec<BlobReader>,
            (Option<CommitId>, u64),
        ) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let pass = admit::<PinSnapshotOp>(&self.shared.admission)?;
        let _held = self.hold(&pass, Role::PinnedSnapshot)?;
        self.log_incarnation(&pass)?;
        let poll = mode == Inventory::Replica;
        let guard = if poll {
            self.shared.checkpointing.try_lock().map_err(|e| match e {
                std::sync::TryLockError::WouldBlock => worth_store::Error::OutsideCoverage.into(),
                std::sync::TryLockError::Poisoned(_) => Error::Poisoned,
            })?
        } else {
            self.checkpoint_guard()?
        };
        let writer = if mode == Inventory::Backup {
            self.await_all_shown()?
        } else {
            self.writer()?
        };
        if poll && !writer.shown.is_empty() {
            return Err(worth_store::Error::OutsideCoverage.into());
        }
        let backup = mode != Inventory::Trace;
        pass.recheck(&self.shared.admission)?;
        let main = backup.then(|| durable_main(&writer.root)).transpose()?;
        let incarnation = writer.root.incarnation.get();
        let (cut, reach) = self.checkpoint_locked(
            writer,
            poll,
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
        pass.recheck(&self.shared.admission)?;
        read(cut, reach, readers, (main, incarnation))
    }
}

/// A separate environment has its own media. Transfer retained content
/// through verified readers, never staging tickets or abandoned uploads.
pub(super) fn seed_blobs(root: &DbRoot, from: &BlobStore, to: &BlobStore) -> Result<(), Error> {
    Ok(from.copy_blobs(Reachability::trace(root)?.live, to)?)
}
