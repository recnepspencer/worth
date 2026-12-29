//! Collecting a home's unreachable blobs, and knowing when there are none.
//!
//! The live set is completed under the writer, where the store's sweep is
//! cut; deleting runs after the writer is released, so commits go on
//! meanwhile. A pass that leaves nothing for the next one records the log
//! position and blob revision it saw, and until one of them moves (or an
//! upload expires) maintenance has nothing to do.

use std::sync::Arc;

use worth_store::{BlobId, BlobSweep, ReclaimLimits};
use worth_value::Timestamp;

use super::{BlobReclamation, Reachability};
use crate::{Error, Home};
use worth_relational::{admit, CheckpointOp};
use worth_relational::{DbRoot, RowKey, Scope, StagedBlobId, SystemCluster};

/// A home as a collection pass that finished everything left it.
#[derive(Clone, Copy)]
pub(crate) struct Settled {
    /// The last log position the pass's checkpoint covered.
    log: u64,
    /// [`worth_store::BlobStore::revision`] once the pass ended.
    blobs: u64,
    /// When the first upload then in custody expires.
    expires: Option<Timestamp>,
}

/// A pass cut under the writer, to collect once it is released.
struct Cut {
    sweep: BlobSweep,
    live: Vec<BlobId>,
    log: u64,
    expires: Option<Timestamp>,
    /// A snapshot kept a blob nothing else does: dropping it logs nothing,
    /// so only another pass can notice.
    snapshots_hold: bool,
}

/// When the upload first to expire does; custody rows sort by expiry.
fn first_expiry(root: &DbRoot) -> Result<Option<Timestamp>, Error> {
    let mut first = None;
    root.home_rows.tree().visit_while(
        RowKey::cluster_range(Scope::Home, SystemCluster::BlobCustody.id()),
        false,
        |key, _| {
            first = Some(StagedBlobId::expiry_of(key));
            false
        },
    )?;
    Ok(first)
}

impl Home {
    /// Whether [`Self::reclaim_blobs`] could find anything to do. Answered
    /// from memory: an idle home reads nothing and publishes no checkpoint.
    /// While a snapshot alone keeps a blob, this stays true.
    pub fn blob_reclaim_due(&self) -> Result<bool, Error> {
        let settled = *self.shared.reclaimed.lock().map_err(|_| Error::Poisoned)?;
        let Some(settled) = settled else {
            return Ok(true);
        };
        Ok(settled.log != self.last_lsn().get()
            || settled.blobs != self.blobs().revision()
            || match settled.expires {
                Some(at) => at <= self.now()?,
                None => false,
            })
    }

    /// Retire one batch of expired uploads, then collect against a durable
    /// cut. Recovery must never replay an extractor against a blob already
    /// collected because a later WAL entry removed its last branch.
    pub fn reclaim_blobs(&self, limits: ReclaimLimits) -> Result<BlobReclamation, Error> {
        let pass = admit::<CheckpointOp>(&self.shared.admission)?;
        self.log_incarnation(&pass)?;
        self.store().check_checkpoint(self.store().last_lsn())?;
        let (uploads_retired, more_uploads) = self.expire_uploads()?;
        // Held to the end: no other checkpoint moves the blobs under a pass.
        let _one = self.checkpoint_guard()?;
        pass.recheck(&self.shared.admission)?;
        let writer = self.writer()?;
        let root = self.root()?;
        let snapshots = self.shared.pins.retained()?;
        let pending: Vec<_> = writer.shown.pending().cloned().collect();
        let cut = self.checkpoint_locked(
            writer,
            false,
            None,
            |cut| {
                let mut reach = Reachability::trace(&root)?;
                let own = reach.live.len();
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
                    // As stored: tracing a spilled record reads no blob.
                    let mut marked = Ok(());
                    (pinned.home_rows.tree()).visit(
                        records.clone(),
                        |_| true,
                        |key, row| {
                            if marked.is_ok()
                                && let Some(fields) = row.cell_of(key.aspect())
                            {
                                marked = reach.mark(fields.held_blobs());
                            }
                        },
                    )?;
                    marked?;
                    previous = pinned;
                }
                for staged in &pending {
                    reach.staged(staged)?;
                }
                reach.walk(cut)?;
                let snapshots_hold = reach.live.len() > own;
                Ok((reach, snapshots_hold))
            },
            |checkpoint, (mut reach, snapshots_hold), latest, suffix| {
                pass.recheck(&self.shared.admission)?;
                for (staged, _) in suffix {
                    reach.staged(staged)?;
                }
                // Only the respliced graph includes the suffix's commits.
                reach.walk(latest)?;
                Ok(Cut {
                    // Under the writer, with the live set complete. A later
                    // commit names only blobs it pins, which the sweep keeps.
                    sweep: self.store().blobs().begin_sweep()?,
                    live: reach.live.into_iter().collect(),
                    log: checkpoint.lsn,
                    expires: first_expiry(latest)?,
                    snapshots_hold,
                })
            },
        )?;
        let (mut report, revision) = cut.sweep.reclaim(&cut.live, limits)?;
        report.more_remaining |= more_uploads;
        let settled = revision.filter(|_| !more_uploads && !cut.snapshots_hold);
        *self.shared.reclaimed.lock().map_err(|_| Error::Poisoned)? =
            settled.map(|blobs| Settled {
                log: cut.log,
                blobs,
                expires: cut.expires,
            });
        Ok(BlobReclamation {
            report,
            uploads_retired,
        })
    }
}
