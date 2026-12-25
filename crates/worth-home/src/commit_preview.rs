//! Preview a fully settled delta against its opening root. Only publication
//! installs the overlay's blobs, advances the WAL and notifies readers.

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_id::{BranchId, CommitSeq, EntityId, RefusalKind, Stamp};
use worth_relational::{
    admit, apply, ActAsPrincipalOp, ActOp, CommitNode, GatePass, GatedOp, InvariantSetDigest,
    MergeSeal, RevertCommitOp,
};
use worth_relational::{DbRoot, LogPosition, Prepared, ReadView, Reader, Tx};
use worth_store::BlobStore;
use worth_value::Timestamp;

mod publication;
use super::Home;
use crate::Error;

/// A private settlement holding its session, snapshot and any run key.
pub struct CommitPreview {
    home: Home,
    evidence: Evidence,
    base: Arc<DbRoot>,
    root: Arc<DbRoot>,
    blobs: BlobStore,
}

impl std::fmt::Debug for CommitPreview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CommitPreview").finish_non_exhaustive()
    }
}

/// One key in use: it stays so while its run, or the preview its run
/// staged, keeps this.
pub(super) struct KeyHold;

enum Evidence {
    /// A keyed run's key is held with the commit that writes its receipt,
    /// so no other run of the key can land while this one still may.
    Action(Box<Prepared>, Freshness, Option<Arc<KeyHold>>),
    Revert(Box<Prepared>, Freshness, Reader, Arc<CommitNode>),
    /// The target and source whose heads decided the merge.
    Merge(
        (BranchId, BranchId),
        Reader,
        Box<worth_relational::Snapshot>,
    ),
}

/// What the commit's freshness is judged by when it publishes nothing:
/// whether it reads the clock, and the lease it relies on.
#[derive(Clone, Copy)]
struct Freshness {
    requires_time: bool,
    lease_deadline: Option<Timestamp>,
    actor: Option<EntityId>,
    preview_at: Timestamp,
    invariant_digest: InvariantSetDigest,
}

impl CommitPreview {
    /// `reader`'s view of the settled head the commit would publish,
    /// disclosed exactly as a view of a published head would be.
    pub fn view(&self, reader: impl Into<Reader>) -> Result<ReadView, Error> {
        let reader = reader.into();
        let schema = self.home.shared.schema.clone();
        let now = self.home.now()?;
        match &self.evidence {
            Evidence::Revert(_, _, actor, _) if *actor != reader => Err(Error::MergePlanChanged),
            Evidence::Action(prepared, ..) | Evidence::Revert(prepared, ..) => {
                prepared.settled_view(schema, self.root.clone(), reader.on(prepared.branch(), now))
            }
            Evidence::Merge((target, _), actor, snapshot) => {
                if reader != *actor {
                    return Err(Error::MergePlanChanged);
                }
                let audience = reader.on(*target, now);
                ReadView::at(schema, self.root.clone(), audience, None)?
                    .merged_view((**snapshot).clone())
            }
        }
    }

    /// The blobs the settled head refers to: those the commit's derived
    /// outputs stored, held in memory, over the home's committed blobs.
    pub fn blobs(&self) -> &BlobStore {
        &self.blobs
    }

    /// Recheck all observations including memo hits. A staged row may need
    /// the settled root to supply its authority. Storage faults propagate.
    pub(super) fn releases(
        &self,
        views: &[&ReadView],
        cached: &[&ReadView],
        until: Option<Timestamp>,
    ) -> Result<bool, Error> {
        let (prepared, fresh) = match &self.evidence {
            Evidence::Action(prepared, fresh, _) => (prepared, fresh),
            Evidence::Revert(prepared, ..) => {
                return self
                    .home
                    .release_on(views, cached, until, false, |published| {
                        let stands = self.base.stands_on(published, [prepared.branch()])?;
                        Ok(stands.then(|| self.root.clone()))
                    });
            }
            // Never reuse assumptions about hidden disputes after a move.
            Evidence::Merge((target, source), ..) => {
                let read = views.iter().chain(cached).map(|view| view.branch());
                let decided = BTreeSet::from_iter([*target, *source].into_iter().chain(read));
                return self
                    .home
                    .release_on(views, cached, until, false, |published| {
                        let stands = self.base.stands_on(published, decided.iter().copied())?;
                        Ok(stands.then(|| self.base.clone()))
                    });
            }
        };
        // Only the settled root has the new child's inherited authority.
        let places_child = prepared
            .delta()
            .and_then(|d| d.commit())
            .is_some_and(|commit| {
                commit.writes.iter().any(|write| {
                    write.after.is_some()
                        && worth_relational::Edge::from_row(&write.key)
                            .is_some_and(|edge| self.home.shared.schema.is_class_edge(edge))
                })
            });
        if !places_child && self.home.release(views, cached, until, false)? {
            return Ok(true);
        }
        self.home
            .release_on(views, cached, until, false, |published| {
                if Arc::ptr_eq(published, &self.base) {
                    return Ok(Some(self.root.clone()));
                }
                match self.home.settle(prepared, published, *fresh) {
                    Err(failed) if is_fault(&failed) => Err(failed),
                    // Refused on the moved root: no root to judge on.
                    settled => Ok(settled.ok()),
                }
            })
    }
}

/// Storage damage can be reported even when a refusal must be withheld.
fn is_fault(failed: &Error) -> bool {
    let spec = failed.spec();
    failed.is_fatal() || (spec.kind == RefusalKind::Internal && spec.s8_oracle_safe)
}

impl Home {
    /// Settle under commit admission without publishing.
    pub fn preview_commit(&self, tx: Tx) -> Result<CommitPreview, Error> {
        match tx.actor() {
            None => self.preview_action(&admit::<ActOp>(&self.shared.admission)?, tx, None),
            Some(_) => self.preview_action(
                &admit::<ActAsPrincipalOp>(&self.shared.admission)?,
                tx,
                None,
            ),
        }
    }

    /// [`Home::preview_commit`] for the operation `pass` admitted, holding
    /// the key of the keyed run `tx` drafts, when it drafts one.
    pub(super) fn preview_action<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        tx: Tx,
        hold: Option<Arc<KeyHold>>,
    ) -> Result<CommitPreview, Error> {
        self.preview_admitted(pass, tx, None, |prepared, fresh| {
            Evidence::Action(prepared, fresh, hold)
        })
    }

    pub(super) fn preview_revert(
        &self,
        pass: &GatePass<RevertCommitOp>,
        tx: Tx,
        reader: Reader,
        node: Arc<CommitNode>,
    ) -> Result<CommitPreview, Error> {
        let merge = MergeSeal::Direct {
            restamped: Vec::new(),
            from: Some(tx.branch()),
            review: Some(pass),
        };
        self.preview_admitted(pass, tx, Some(merge), |prepared, fresh| {
            Evidence::Revert(prepared, fresh, reader, node)
        })
    }

    fn preview_admitted<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        mut tx: Tx,
        merge: Option<MergeSeal<'_>>,
        evidence: impl FnOnce(Box<Prepared>, Freshness) -> Evidence,
    ) -> Result<CommitPreview, Error> {
        pass.recheck(&self.shared.admission)?;
        self.check_health()?;
        let preview_at = self.now()?;
        self.check_seal(&mut tx, Some(preview_at))?;
        let fresh = Freshness {
            requires_time: tx.requires_clock(),
            lease_deadline: tx.lease_deadline(),
            actor: tx.actor(),
            preview_at,
            invariant_digest: self.shared.schema.invariant_digest(),
        };
        let base = tx.opening_root().clone();
        let (prepared, blobs) = self.seal_draft(tx, merge)?;
        let root = self.settle(&prepared, &base, fresh)?;
        Ok(CommitPreview {
            home: self.clone(),
            evidence: evidence(Box::new(prepared), fresh),
            base,
            root,
            blobs,
        })
    }

    /// Validate and apply in memory, including unchanged decisions.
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
        pair: (BranchId, BranchId),
        reader: Reader,
        snapshot: worth_relational::Snapshot,
        blobs: BlobStore,
    ) -> Self {
        Self {
            home: home.clone(),
            base: root.clone(),
            root: root.clone(),
            evidence: Evidence::Merge(pair, reader, Box::new(snapshot)),
            blobs,
        }
    }
}
