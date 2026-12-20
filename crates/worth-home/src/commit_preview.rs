//! Previewing a commit entirely in memory: the transaction is admitted,
//! sealed and decided exactly as [`Home::commit`] would, every derived
//! output settled, every law, constraint and bound rule judged and the
//! record it would log measured against the store's frame limit, but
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
use worth_value::Timestamp;

use super::Home;
use crate::Error;

/// A sealed commit settled in memory over the root it began on, never
/// published. Holding it holds the transaction's session and snapshot.
pub struct CommitPreview {
    home: Home,
    evidence: Evidence,
    base: Arc<DbRoot>,
    root: Arc<DbRoot>,
    blobs: BlobStore,
}

enum Evidence {
    Action(Box<Prepared>, Freshness),
    Merge(worth_id::BranchId, Reader, Box<worth_relational::Snapshot>),
}

/// What the commit's freshness is judged by when it publishes nothing:
/// whether it reads the clock, and the lease it relies on.
#[derive(Clone, Copy)]
struct Freshness {
    requires_time: bool,
    lease_deadline: Option<Timestamp>,
}

impl CommitPreview {
    /// `reader`'s view of the settled head the commit would publish,
    /// disclosed exactly as a view of a published head would be.
    pub fn view(&self, reader: impl Into<Reader>) -> Result<ReadView, Error> {
        let reader = reader.into();
        let schema = self.home.shared.schema.clone();
        let now = self.home.now()?;
        match &self.evidence {
            Evidence::Action(prepared, _) => {
                prepared.settled_view(schema, self.root.clone(), reader.on(prepared.branch(), now))
            }
            Evidence::Merge(branch, actor, snapshot) => {
                if reader != *actor {
                    return Err(Error::MergePlanChanged);
                }
                Ok(
                    ReadView::at(schema, self.root.clone(), reader.on(*branch, now), None)?
                        .merged_view((**snapshot).clone()),
                )
            }
        }
    }

    /// The blobs the settled head refers to: those the commit's derived
    /// outputs stored, held in memory, over the home's committed blobs.
    pub fn blobs(&self) -> &BlobStore {
        &self.blobs
    }

    /// Whether what `views` of the settled head disclosed may still be
    /// released, as [`Home::release_after`] judges a published head's views:
    /// on the published root when the reader's authority there still
    /// covers them, and otherwise on what the commit would settle on that
    /// root now, so rows and edges only the commit makes judge as the
    /// commit would leave them. A commit that would no longer settle there
    /// (a commit on that root loses the race, as its retry would) releases
    /// nothing.
    pub(super) fn releases(
        &self,
        views: &[&ReadView],
        until: Option<Timestamp>,
    ) -> Result<bool, Error> {
        let Evidence::Action(prepared, fresh) = &self.evidence else {
            // A disclosed merge may have assumed target for invisible disputes.
            // Never replay those assumptions on a different publication.
            return self.home.release_on(views, &[], until, false, |root| {
                Ok(Arc::ptr_eq(root, &self.base).then(|| root.clone()))
            });
        };
        if self.home.release(views, &[], until, false)? {
            return Ok(true);
        }
        self.home.release_on(views, &[], until, false, |published| {
            if Arc::ptr_eq(published, &self.base) {
                return Ok(Some(self.root.clone()));
            }
            // A commit refused on the moved root leaves no root to judge on.
            Ok(self.home.settle(prepared, published, *fresh).ok())
        })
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
        self.check_health()?;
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
        let fresh = Freshness {
            requires_time: tx.requires_clock(),
            lease_deadline: tx.lease_deadline(),
        };
        let base = tx.opening_root().clone();
        let blobs = self.shared.store.blobs().overlay();
        let prepared = self.gate_answer(base.clone(), tx.gate_audience(), None, |disclose| {
            Prepared::seal_tx(tx, None, disclose, self.shared.config.workers, &blobs)
        })?;
        let root = self.settle(&prepared, &base, fresh)?;
        Ok(CommitPreview {
            home: self.clone(),
            evidence: Evidence::Action(Box::new(prepared), fresh),
            base,
            root,
            blobs,
        })
    }

    /// `prepared` decided on `base` as a commit publishing there would be
    /// ([`Home::validate_prepared`]) and its delta applied in memory:
    /// refused as that commit would be, its observations judged fresh as
    /// they would be even when it changes nothing.
    fn settle(
        &self,
        prepared: &Prepared,
        base: &Arc<DbRoot>,
        fresh: Freshness,
    ) -> Result<Arc<DbRoot>, Error> {
        match self.validate_prepared(prepared, base)? {
            None => {
                if !prepared.unobserved() || fresh.requires_time || fresh.lease_deadline.is_some() {
                    prepared.check_fresh(|| self.now(), fresh.lease_deadline)?;
                }
                Ok(base.clone())
            }
            Some((mut delta, sealed)) => {
                self.bind_effect_policy(base, &mut delta)?;
                let position = self.next_position()?;
                let root = apply(base, &self.shared.schema, &delta, position, sealed)?;
                // The record the commit would log, refused as its log would
                // refuse it, before the clock is judged, as the commit does.
                super::publish::record(delta, self.store().max_commit_bytes())?;
                prepared.check_fresh(|| self.now(), fresh.lease_deadline)?;
                Ok(Arc::new(root))
            }
        }
    }

    /// The position the next published delta would take.
    fn next_position(&self) -> Result<LogPosition, Error> {
        let lsn = (self.last_lsn().get().checked_add(1)).ok_or(worth_store::Error::Exhausted)?;
        let stamp = Stamp::new(self.store().epoch(), CommitSeq::new(lsn));
        Ok(LogPosition { lsn, stamp })
    }
}

impl CommitPreview {
    pub(super) fn merge(
        home: &Home,
        root: &Arc<DbRoot>,
        target: worth_id::BranchId,
        reader: Reader,
        snapshot: worth_relational::Snapshot,
        blobs: BlobStore,
    ) -> Self {
        Self {
            home: home.clone(),
            base: root.clone(),
            root: root.clone(),
            evidence: Evidence::Merge(target, reader, Box::new(snapshot)),
            blobs,
        }
    }
}
