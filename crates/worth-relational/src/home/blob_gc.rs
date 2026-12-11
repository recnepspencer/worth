//! Reachability belongs to the spine. Trace each retained commit's
//! writes once, regardless of how many forks share it. The genesis is
//! empty, so the union of those writes covers every historical snapshot,
//! including materialized producer outputs. Home rows never rewind.

use std::collections::BTreeSet;

use worth_id::CommitId;
use worth_store::{BlobId, BlobStore, ReclaimLimits, ReclaimReport};
use worth_value::Value;

use super::Home;
use crate::commit::{DbRoot, Staged, Step};
use crate::effects::EffectPayload;
use crate::lifecycle::{admit, CheckpointOp};
use crate::rows::{RowKey, Scope, SystemCluster, TagRow};
use crate::Error;

fn mark(live: &mut BTreeSet<BlobId>, fields: &[Value]) {
    for field in fields {
        if let Value::Blob(blob) = field {
            live.insert(BlobId::from_bytes(blob.chunk_root()));
        }
    }
}

/// Keep every reference recovery can encounter, including writes replaced
/// again before the current root became visible.
fn wal_suffix_mark(live: &mut BTreeSet<BlobId>, staged: &Staged) {
    for change in &staged.changes {
        if let Some(fields) = &change.after {
            mark(live, fields);
        }
    }
    for step in &staged.steps {
        if let Step::Home {
            writes, effects, ..
        } = step
        {
            for write in writes {
                if let Some(fields) = &write.after {
                    mark(live, fields);
                }
            }
            for effect in effects {
                if let EffectPayload::Blob(blob) = effect.payload {
                    live.insert(BlobId::from_bytes(blob.chunk_root()));
                }
            }
        }
    }
}

impl DbRoot {
    pub(super) fn retained_blobs(
        &self,
        mut tips: Vec<CommitId>,
    ) -> Result<BTreeSet<BlobId>, Error> {
        let mut live = BTreeSet::new();
        for branch in self.branches.values() {
            tips.push(branch.head);
            tips.extend(branch.redo_tip);
        }
        // Effects, compute checkpoints, finished uploads, records and tags.
        let mut decoded = Ok(());
        self.home_rows.tree().visit(
            ..,
            |_| true,
            |key, row| {
                if let Some(fields) = row.cell_of(key.aspect()) {
                    mark(&mut live, fields);
                    if key.cluster() == SystemCluster::Tags.id() {
                        match TagRow::decode(fields) {
                            Ok(tag) => tips.push(tag.commit),
                            Err(error) => decoded = Err(error),
                        }
                    }
                }
            },
        )?;
        decoded?;
        let mut seen = BTreeSet::new();
        while let Some(id) = tips.pop() {
            if !seen.insert(id) {
                continue;
            }
            let node = self.commit(id)?;
            tips.extend(&node.parents);
            for write in node.writes.load()?.iter() {
                if let Some(fields) = &write.after {
                    mark(&mut live, fields);
                }
            }
        }
        Ok(live)
    }
}

impl Home {
    /// Retire one batch of expired uploads, then collect against a durable
    /// cut. Recovery must never replay an extractor against a blob already
    /// collected because a later WAL entry removed its last branch.
    pub fn reclaim_blobs(&self, limits: ReclaimLimits) -> Result<ReclaimReport, Error> {
        let pass = admit::<CheckpointOp>(&self.shared.admission)?;
        let more = self.expire_uploads()?;
        let _one = self
            .shared
            .checkpointing
            .lock()
            .map_err(|_| Error::Poisoned)?;
        pass.recheck(&self.shared.admission)?;
        let writer = self.writer()?;
        let root = self.root()?;
        let snapshots = self.shared.pins.retained()?;
        let pending: Vec<_> = writer.shown.pending().cloned().collect();
        self.checkpoint_locked(
            writer,
            || {
                let tips = snapshots.iter().filter_map(|pin| pin.commit).collect();
                let mut live = root.retained_blobs(tips)?;
                let records = RowKey::cluster_range(Scope::Home, SystemCluster::Records.id());
                for home_record_root in snapshots.iter().filter_map(|pin| pin.records.as_ref()) {
                    home_record_root
                        .home_rows
                        .scan(&records, |_, row| mark(&mut live, row.cell()))?;
                }
                for staged in &pending {
                    wal_suffix_mark(&mut live, staged);
                }
                Ok(live)
            },
            |_, mut live, suffix| {
                pass.recheck(&self.shared.admission)?;
                for (staged, _) in suffix {
                    wal_suffix_mark(&mut live, staged);
                }
                let ids: Vec<_> = live.into_iter().collect();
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
    for id in root.retained_blobs(Vec::new())? {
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
