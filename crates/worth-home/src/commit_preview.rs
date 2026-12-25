//! Previewing a commit entirely in memory: the transaction is admitted,
//! sealed and decided exactly as [`Home::commit`] would, every derived
//! output settled, every law, constraint and bound rule judged and the
//! record it would log measured against the store's frame limit, but
//! its delta is applied to the root it began on in memory and never
//! published. A preview writes nothing: no WAL record, no LSN, no branch,
//! no checkpoint. Derived blobs land in an overlay of the home's blob
//! store that keeps them in memory and reads through to the committed
//! blobs; it drops with the preview.

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_id::{BranchId, CommitSeq, EntityId, RefusalKind, Stamp};
use worth_relational::{
    admit, apply, ActAsPrincipalOp, ActOp, GatePass, GatedOp, InvariantSetDigest, KeyedRunOp,
};
use worth_relational::{DbRoot, LogPosition, Prepared, ReadView, Reader, Tx};
use worth_store::BlobStore;
use worth_value::Timestamp;

use super::publish::group::{FenceCheck, Submission};
use super::{CommitOutcome, Home};
use crate::Error;

/// A sealed commit settled in memory over the root it began on, never
/// published. Holding it holds the transaction's session and snapshot, and
/// a keyed run's key.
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
            Evidence::Action(prepared, ..) => {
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

    /// Publishes this already-settled preview directly without re-running
    /// settlement, provided `(head, authority, policy)` has not moved since
    /// previewing. Returns a typed refusal (`HeadMoved` or `Conflict`) if
    /// anything moved, leaving the home untouched.
    pub fn publish(self) -> CommitOutcome {
        // The key is held until the outcome is known, as a run's is.
        let (prepared, fresh, hold) = match self.evidence {
            Evidence::Action(prepared, fresh, hold) => (prepared, fresh, hold),
            Evidence::Merge(..) => return CommitOutcome::ProvenNoEffect(Error::MergePlanChanged),
        };
        let (home, settled) = (&self.home, (prepared, self.base, self.blobs));
        let admission = &home.shared.admission;
        let admitted = match (&hold, fresh.actor) {
            (Some(_), _) => admit::<KeyedRunOp>(admission)
                .map(|pass| home.publish_preview_admitted(&pass, settled, fresh)),
            (None, Some(_)) => admit::<ActAsPrincipalOp>(admission)
                .map(|pass| home.publish_preview_admitted(&pass, settled, fresh)),
            (None, None) => admit::<ActOp>(admission)
                .map(|pass| home.publish_preview_admitted(&pass, settled, fresh)),
        };
        admitted.unwrap_or_else(CommitOutcome::ProvenNoEffect)
    }

    /// Whether what `views` of the settled head disclosed may still be
    /// released, as [`Home::release_after`] judges a published head's views:
    /// on the published root when the reader's authority there still
    /// covers them, and otherwise on what the commit would settle on that
    /// root now, so rows and edges only the commit makes judge as the
    /// commit would leave them. A commit that would no longer settle there
    /// (a commit on that root loses the race, as its retry would) releases
    /// nothing; damaged storage met there is returned as that error.
    /// `cached` views also answered from durable memos.
    pub(super) fn releases(
        &self,
        views: &[&ReadView],
        cached: &[&ReadView],
        until: Option<Timestamp>,
    ) -> Result<bool, Error> {
        let (prepared, fresh) = match &self.evidence {
            Evidence::Action(prepared, fresh, _) => (prepared, fresh),
            // A disclosed merge may have assumed target for invisible
            // disputes. Never replay those assumptions on a publication
            // that decides differently: judge them where they were made,
            // while everything that decided them stands.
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
        // A new class child inherits through an edge absent from the
        // published head, even though it leaves existing rows' epoch alone.
        // Judge such an answer on the settlement that supplies that edge.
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

/// Whether settling broke down rather than refused the commit: the home
/// failed, or a page or blob it had to read is damaged. That decides
/// nothing about the reader, so it is told as the commit would tell it.
/// Damage to one artifact stops no other Home work, so it is wider than
/// [`Error::is_fatal`]. A failure whose shape may disclose a row stays
/// withheld.
fn is_fault(failed: &Error) -> bool {
    let spec = failed.spec();
    failed.is_fatal() || (spec.kind == RefusalKind::Internal && spec.s8_oracle_safe)
}

impl Home {
    /// What committing `tx` would publish, settled in memory and admitted
    /// as [`Home::commit`] admits it: refused exactly as that commit would
    /// be, and otherwise writing nothing.
    pub fn preview_commit(&self, tx: Tx) -> Result<CommitPreview, Error> {
        match tx.actor() {
            None => self.preview_admitted(&admit::<ActOp>(&self.shared.admission)?, tx, None),
            Some(_) => self.preview_admitted(
                &admit::<ActAsPrincipalOp>(&self.shared.admission)?,
                tx,
                None,
            ),
        }
    }

    /// [`Home::preview_commit`] for the operation `pass` admitted, holding
    /// the key of the keyed run `tx` drafts, when it drafts one.
    pub(super) fn preview_admitted<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        mut tx: Tx,
        hold: Option<Arc<KeyHold>>,
    ) -> Result<CommitPreview, Error> {
        pass.recheck(&self.shared.admission)?;
        self.check_health()?;
        if tx.opening_root().home != self.store().home()
            || !tx.snapshot_pin().belongs_to(&self.shared.pins)
        {
            return Err(Error::ForeignView);
        }
        self.rollout_admits(&mut tx)?;
        let preview_at = self.now()?;
        if tx.requires_clock() {
            tx.refresh_authority(preview_at)?;
        }
        tx.check_lease_standing()?;
        let fresh = Freshness {
            requires_time: tx.requires_clock(),
            lease_deadline: tx.lease_deadline(),
            actor: tx.actor(),
            preview_at,
            invariant_digest: self.shared.schema.invariant_digest(),
        };
        let base = tx.opening_root().clone();
        let blobs = self.shared.store.blobs().overlay();
        let prepared = self.gate_answer(base.clone(), tx.gate_audience(), None, |disclose| {
            Prepared::seal_tx(
                tx,
                None,
                disclose,
                self.shared.config.workers,
                &blobs,
                &|| self.now(),
            )
        })?;
        let root = self.settle(&prepared, &base, fresh)?;
        Ok(CommitPreview {
            home: self.clone(),
            evidence: Evidence::Action(Box::new(prepared), fresh, hold),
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

    fn publish_preview_admitted<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        (prepared, base, blobs): (Box<Prepared>, Arc<DbRoot>, BlobStore),
        fresh: Freshness,
    ) -> CommitOutcome {
        if let Err(closed) = pass.recheck(&self.shared.admission) {
            return CommitOutcome::ProvenNoEffect(closed);
        }
        let branch = prepared.branch();
        let expected = match base.reference(branch) {
            Ok(reference) => reference.token(base.home),
            Err(error) => return CommitOutcome::ProvenNoEffect(error),
        };
        let mut branches = vec![branch];
        branches.extend(prepared.adopted());
        let strict = prepared.durable();
        let action = Submission {
            home: self.clone(),
            branch,
            lease: super::leases::single_subject(prepared.delta()),
            requires_time: fresh.requires_time,
            lease_deadline: fresh.lease_deadline,
            fence: pass.fence(),
            expected: Some(expected),
            check: FenceCheck::Preview {
                base,
                invariant_digest: fresh.invariant_digest,
                actor: fresh.actor,
                preview_at: fresh.preview_at,
            },
            prepared,
            blobs,
        };
        if strict && branches.len() == 1 {
            return self.submit(pass, action);
        }
        let lanes = match self.lanes(&branches) {
            Ok(lanes) => lanes,
            Err(refused) => return CommitOutcome::ProvenNoEffect(refused),
        };
        let mut wakes = Vec::new();
        let outcome = self.publish_submission(pass, &lanes, action, &mut wakes);
        self.release_lanes(lanes, wakes);
        outcome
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
