//! Reachability belongs to the spine. Trace each retained commit's
//! writes once, regardless of how many forks share it. The genesis is
//! empty, so the union of those writes covers every historical snapshot,
//! including materialized producer outputs. Home rows never rewind.

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_id::CommitId;
use worth_store::{BlobId, BlobStore, ReclaimLimits, ReclaimReport, RootPin};
use worth_value::Value;

use super::Home;
use crate::commit::{DbRoot, Staged, Step};
use crate::effects::EffectPayload;
use crate::lifecycle::{admit, CheckpointOp};
use crate::rows::{RowKey, Scope, SystemCluster, TagRow};
use crate::Error;

/// One visited set for the root and any additional commits needed by GC.
#[derive(Default)]
struct Reachability {
    live: BTreeSet<BlobId>,
    seen: BTreeSet<CommitId>,
    tips: Vec<CommitId>,
}

impl Reachability {
    fn mark(&mut self, fields: &[Value]) {
        for field in fields {
            if let Value::Blob(blob) = field {
                self.live.insert(BlobId::from_bytes(blob.chunk_root()));
            }
        }
    }

    fn home_row(&mut self, key: &RowKey, fields: &[Value]) -> Result<(), Error> {
        if key.cluster() == SystemCluster::Tags.id() {
            self.tips.push(TagRow::decode(fields)?.commit);
        } else {
            self.mark(fields);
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
                for write in writes {
                    if let Some(fields) = &write.after {
                        self.home_row(&write.key, fields)?;
                    }
                }
                for effect in effects {
                    if let EffectPayload::Blob(blob) = effect.payload {
                        self.live.insert(BlobId::from_bytes(blob.chunk_root()));
                    }
                }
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
            for write in node.writes.load()?.iter() {
                if let Some(fields) = &write.after {
                    self.mark(fields);
                }
            }
        }
        Ok(())
    }

    fn trace(root: &DbRoot) -> Result<Self, Error> {
        let mut reach = Self::default();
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
    /// belong only to GC. Writers continue while `read` runs, but it must
    /// not call checkpoint, blob GC, environment fork or close on this home.
    pub fn with_checkpoint_inventory<R>(
        &self,
        read: impl FnOnce(u64, &RootPin, &BTreeSet<BlobId>, &BTreeSet<CommitId>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let pass = admit::<CheckpointOp>(&self.shared.admission)?;
        let _one = self.checkpoint_guard()?;
        pass.recheck(&self.shared.admission)?;
        let ((lsn, pin), reach) = self.checkpoint_locked(
            self.writer()?,
            Reachability::trace,
            |checkpoint, reach, _, _| Ok((checkpoint, reach)),
        )?;
        read(lsn, &pin, &reach.live, &reach.seen)
    }

    /// Retire one batch of expired uploads, then collect against a durable
    /// cut. Recovery must never replay an extractor against a blob already
    /// collected because a later WAL entry removed its last branch.
    pub fn reclaim_blobs(&self, limits: ReclaimLimits) -> Result<ReclaimReport, Error> {
        let pass = admit::<CheckpointOp>(&self.shared.admission)?;
        let more = self.expire_uploads()?;
        let _one = self.checkpoint_guard()?;
        pass.recheck(&self.shared.admission)?;
        let writer = self.writer()?;
        let root = self.root()?;
        let snapshots = self.shared.pins.retained()?;
        let pending: Vec<_> = writer.shown.pending().cloned().collect();
        self.checkpoint_locked(
            writer,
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
                    pinned
                        .home_rows
                        .scan(&records, |_, row| reach.mark(row.cell()))?;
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
        let mut reader = from.reader(id)?;
        let mut writer = to.writer()?;
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let count = std::io::Read::read(&mut reader, &mut buffer)
                .map_err(|_| Error::Corrupt("forked blob chunk"))?;
            if count == 0 {
                break;
            }
            writer.push(
                buffer
                    .get(..count)
                    .ok_or(Error::Corrupt("forked blob length"))?,
            )?;
        }
        if writer.commit()? != id {
            return Err(Error::Corrupt("forked blob digest"));
        }
    }
    Ok(())
}
