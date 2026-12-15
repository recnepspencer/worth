//! Previewing a commit entirely in memory: the transaction is admitted,
//! sealed and decided exactly as [`Home::commit`] would, every derived
//! output settled and every law, constraint and bound rule judged, but
//! its delta is applied to the root it began on in memory and never
//! published. A preview writes nothing: no WAL record, no LSN, no branch,
//! no checkpoint. Derived blobs land in an overlay of the home's blob
//! store that keeps them in memory and reads through to the committed
//! blobs; it drops with the preview.

use std::sync::Arc;

use worth_id::{CommitSeq, Stamp};
use worth_relational::{admit, apply, ActAsPrincipalOp, ActOp, GatePass, GatedOp};
use worth_relational::{DbRoot, LogPosition, Prepared, ReadView, Reader, Tx};
use worth_store::BlobStore;

use super::Home;
use crate::Error;

/// A sealed commit settled in memory over the root it began on, never
/// published. Holding it holds the transaction's session and snapshot.
pub struct CommitPreview {
    home: Home,
    prepared: Prepared,
    root: Arc<DbRoot>,
    blobs: BlobStore,
}

impl CommitPreview {
    /// `reader`'s view of the settled head the commit would publish,
    /// disclosed exactly as a view of a published head would be.
    pub fn view(&self, reader: impl Into<Reader>) -> Result<ReadView, Error> {
        let audience = reader.into().on(self.prepared.branch(), self.home.now()?);
        let schema = self.home.shared.schema.clone();
        self.prepared
            .settled_view(schema, self.root.clone(), audience)
    }

    /// The blobs the settled head refers to: those the commit's derived
    /// outputs stored, held in memory, over the home's committed blobs.
    pub fn blobs(&self) -> &BlobStore {
        &self.blobs
    }
}

impl Home {
    /// What committing `tx` would publish, settled in memory and admitted
    /// as [`Home::commit`] admits it: refused exactly as that commit would
    /// be, and otherwise writing nothing.
    pub fn preview_commit(&self, tx: Tx) -> Result<CommitPreview, Error> {
        match tx.actor() {
            None => self.preview_admitted(&admit::<ActOp>(&self.shared.admission)?, tx),
            Some(_) => {
                self.preview_admitted(&admit::<ActAsPrincipalOp>(&self.shared.admission)?, tx)
            }
        }
    }

    fn preview_admitted<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        mut tx: Tx,
    ) -> Result<CommitPreview, Error> {
        pass.recheck(&self.shared.admission)?;
        if tx.opening_root().home != self.store().home()
            || !tx.snapshot_pin().belongs_to(&self.shared.pins)
        {
            return Err(Error::ForeignView);
        }
        self.rollout_admits(&mut tx)?;
        if tx.requires_clock() {
            tx.refresh_authority(self.now()?)?;
        }
        tx.check_lease_standing()?;
        let lease_deadline = tx.lease_deadline();
        let base = tx.opening_root().clone();
        let blobs = self.shared.store.blobs().overlay();
        let prepared = Prepared::seal_tx(tx, None, self.shared.config.workers, &blobs)?;
        let at = prepared.probe_audience().map(|_| self.now()).transpose()?;
        let root = match prepared.admit_on_root(&base, at)? {
            None => base,
            Some((mut delta, sealed)) => {
                prepared.check_fresh(|| self.now(), lease_deadline)?;
                self.bind_effect_policy(&base, &mut delta)?;
                Arc::new(apply(
                    &base,
                    &self.shared.schema,
                    &delta,
                    self.next_position()?,
                    sealed,
                )?)
            }
        };
        Ok(CommitPreview {
            home: self.clone(),
            prepared,
            root,
            blobs,
        })
    }

    /// The position the next published delta would take.
    fn next_position(&self) -> Result<LogPosition, Error> {
        let lsn = (self.last_lsn().get().checked_add(1)).ok_or(worth_store::Error::Exhausted)?;
        let stamp = Stamp::new(self.store().epoch(), CommitSeq::new(lsn));
        Ok(LogPosition { lsn, stamp })
    }
}
