//! Graceful close: an admission fence, a census of every live holder by
//! role, and a final checkpoint once the census drains. Sessions and pinned
//! snapshots count themselves through a refcounted `Holder` that the
//! drop of the transaction or view returns. Gestures, subscriptions, active
//! blob holders and in-flight effects are counted where they already
//! live, so the census never keeps a second ledger of them. A memory-only
//! branch is speculative: none outlives a clean close.

use std::ops::{Deref, DerefMut};
use std::sync::MutexGuard;

use worth_id::{usize_to_u64, BranchId};
use worth_store::BlobWriter;

use super::record_edit::Records;
use super::{Home, Writer};
use crate::Error;
use worth_relational::DurabilityPolicy;
use worth_relational::RefOp;
use worth_relational::{
    admit, CloseOp, GatePass, GatedOp, HoldSessionOp, Holder, HolderCensus, HomeLifecycle, Role,
    StageBlobOp,
};
use worth_relational::{DbRoot, RootDelta};

/// A session of a front door above the spine: counted in the census as
/// one session until dropped, so the close fence and census here are the
/// only ones a front door needs.
pub struct SessionHold {
    _held: Holder,
}

impl Home {
    /// The one door to publication: the writer, entered only while the
    /// fence of the operation `pass` admitted still admits it. Decided
    /// under the writer lock, as the close's census is, so nothing
    /// publishes after a close sealed the home, and nothing but a drain
    /// once it began closing.
    pub(super) fn enter_writer<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
    ) -> Result<WriterGuard<'_>, Error> {
        if self.store().is_snapshot() {
            return Err(Error::Store(worth_store::Error::InvalidConfig {
                reason: "read-only snapshot",
            }));
        }
        let writer = self.writer()?;
        pass.recheck(&self.shared.admission)?;
        if !writer.root.reference(worth_relational::MAIN)?.is_live() {
            return Err(Error::EffectPosture {
                branch: worth_relational::MAIN,
            });
        }
        Ok(WriterGuard { writer })
    }

    /// Counts a holder of `role` for the operation `pass` admitted, then
    /// checks its fence.
    pub(crate) fn hold<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        role: Role,
    ) -> Result<Holder, Error> {
        Holder::admit(&self.shared.admission, role, pass.fence())
    }

    /// Counts a front door's session, refused with `HomeClosed` once the
    /// home began closing; it is counted before the fence is checked, so a
    /// close either counts it or this refuses.
    pub fn hold_session(&self) -> Result<SessionHold, Error> {
        let pass = admit::<HoldSessionOp>(&self.shared.admission)?;
        let held = self.hold(&pass, Role::Session)?;
        Ok(SessionHold { _held: held })
    }

    /// The live holders of this home now, by role.
    pub fn census(&self) -> Result<HolderCensus, Error> {
        self.census_of(&*self.root()?)
    }

    /// The census against `root`: under the writer lock, the root the
    /// last publication installed, which a reader's published root may
    /// still trail while that publication syncs. Only claims of this
    /// process's incarnation are live, logged or deferred.
    fn census_of(&self, root: &DbRoot) -> Result<HolderCensus, Error> {
        let admission = &self.shared.admission;
        let gestures = root
            .branches
            .values()
            .filter(|reference| reference.gesture_of.is_some())
            .count();
        let subscriptions = self.shared.live.lock().map_err(|_| Error::Poisoned)?.len();
        // An archived claim is evidence, never a holder of this process.
        let in_flight = if root.reference(worth_relational::MAIN)?.is_live() {
            (root.home_rows).current_flights(self.incarnation())?
        } else {
            0
        };
        Ok(HolderCensus {
            sessions: admission.holders(Role::Session),
            pinned_snapshots: admission.holders(Role::PinnedSnapshot),
            workspace_gestures: usize_to_u64(gestures),
            live_subscriptions: usize_to_u64(subscriptions),
            blob_staging_leases: usize_to_u64(self.shared.store.blobs().active_holders()),
            in_flight_effects: in_flight,
        })
    }

    /// Closes the home. The first call raises the admission fence: from
    /// then on no new session, snapshot, gesture, subscription, blob lease
    /// or publication of any kind is admitted, except a report settling an
    /// effect already in flight, so claims can drain. While any holder is
    /// live it refuses with the census rather than abandon them. Once the
    /// census is empty, every memory-only branch whose protection does not
    /// forbid deleting it is discarded, each in a delta of its own whose
    /// records are retired with it. Then, under the home lane, so nothing can
    /// publish in between — the home is sealed against every publication,
    /// checkpointed, and closed. A crash before the checkpoint may leave a
    /// memory-only branch, speculative still.
    pub fn close(&self) -> Result<(), Error> {
        let pass = admit::<CloseOp>(&self.shared.admission)?;
        self.shared.admission.advance(HomeLifecycle::Closing);
        if self.store().is_snapshot() {
            self.shared.admission.advance(HomeLifecycle::Closed);
            return Ok(());
        }
        if self.drained(false)? {
            return Ok(());
        }
        self.discard_speculative(&pass)?;
        // A clean open that logged nothing keeps nothing, unless a read
        // latched a later clock: that must survive into the checkpoint.
        if !self.unchanged()? {
            self.log_incarnation(&pass)?;
        }
        if self.drained(true)? {
            return Ok(());
        }
        // Sealed: only a deferral `unchanged` kept is still pending here.
        let opened = self.writer()?.opening.is_none();
        if opened && self.branch(worth_relational::MAIN)?.is_live() {
            if self.store().archive_holding() {
                self.cover_held_tail()?;
            }
            self.checkpoint_unlocked()?;
        } else if opened {
            self.store().fence_tail()?;
        }
        self.shared.admission.advance(HomeLifecycle::Closed);
        Ok(())
    }

    /// Durably advances the on-disk `durable_tail` floor to the synced WAL tip.
    /// Useful under [`worth_store::TailFence::WalDurable`] before handing a
    /// directory to an external read-only snapshot reader.
    pub fn fence_tail(&self) -> Result<u64, Error> {
        Ok(self.store().fence_tail()?.get())
    }

    /// Refuses with the census while any holder is live, then seals the
    /// home when `seal` asks; answers whether it is closed already. The
    /// census and the seal share one hold of the home lane, so nothing
    /// publishes in between; once sealed nothing publishes at all, and the
    /// checkpoint runs without it. A second close checkpoints the same
    /// root again, after the first.
    fn drained(&self, seal: bool) -> Result<bool, Error> {
        let admission = &self.shared.admission;
        let writer = self.writer()?;
        match admission.state() {
            HomeLifecycle::Closed => return Ok(true),
            HomeLifecycle::Open | HomeLifecycle::Closing => {
                let census = self.census_of(&writer.root)?;
                if census.total() > 0 {
                    return Err(Error::HoldersRemain(census));
                }
                if seal {
                    admission.advance(HomeLifecycle::Sealed);
                }
            }
            HomeLifecycle::Sealed => {}
        }
        Ok(false)
    }

    /// Discards every memory-only branch of a drained home whose
    /// protection does not forbid deleting it, each decided on the newest
    /// root: one another close discarded first, or any once the home is
    /// sealed, is left alone. The branches are read once every appended
    /// delta is shown: a fork still waiting behind another's sync has no
    /// lane until readers see it. No fork is admitted while closing.
    fn discard_speculative(&self, pass: &GatePass<CloseOp>) -> Result<(), Error> {
        let speculative: Vec<BranchId> = (self.await_all_shown()?.root.branches.values())
            .filter(|reference| reference.durability == DurabilityPolicy::MemoryOnly)
            .map(|reference| reference.id)
            .collect();
        let admission = &self.shared.admission;
        for branch in speculative {
            let lanes = self.lanes(&[branch])?;
            let discarded = self.publish_home(pass, lanes, |root, _| {
                if admission.state() >= HomeLifecycle::Sealed
                    || !root.branches.contains_key(&branch)
                    || root.protection(branch)?.forbids_delete()
                {
                    return Ok(None);
                }
                let mut records = Records::new(root);
                records.discard(branch)?;
                let home = records.settled(Vec::new())?;
                Ok::<_, Error>(Some((
                    RootDelta::transaction(vec![RefOp::CloseRef { branch }], home),
                    None,
                )))
            });
            discarded?.into_result()?;
        }
        Ok(())
    }

    /// Whether this open still defers its incarnation and read no time
    /// later than it recovered.
    fn unchanged(&self) -> Result<bool, Error> {
        let latest = self.shared.clock.latest();
        Ok(self
            .writer()?
            .opening
            .as_ref()
            .is_some_and(|o| o.clock == latest))
    }

    /// Where this home stands in its lifecycle now.
    pub fn lifecycle(&self) -> HomeLifecycle {
        self.shared.admission.state()
    }

    /// Whether the home began closing.
    pub fn is_closing(&self) -> bool {
        self.lifecycle() >= HomeLifecycle::Closing
    }

    /// Counts an active upload until commit, abort or drop. A parked log
    /// survives independently of the close census. A clean open's first
    /// lease logs its deferred incarnation with the epoch it reserved.
    pub fn stage_blob(&self) -> Result<BlobWriter, Error> {
        // A closed door mints no lease, so it reserves no epoch. The lease
        // exists before the fence is checked again, as a holder is counted
        // first: a close either counts it or this aborts it.
        let pass = admit::<StageBlobOp>(&self.shared.admission)?;
        let writer = self.shared.store.blobs().writer()?;
        let admitted =
            (pass.recheck(&self.shared.admission)).and_then(|()| self.log_incarnation(&pass));
        if let Err(refused) = admitted {
            drop(writer.abort());
            return Err(refused);
        }
        Ok(writer)
    }
}

/// The writer, admitted to publish: minted only by
/// [`Home::enter_writer`], so every publication passed the close fence.
pub(super) struct WriterGuard<'h> {
    writer: MutexGuard<'h, Writer>,
}

impl Deref for WriterGuard<'_> {
    type Target = Writer;

    fn deref(&self) -> &Writer {
        &self.writer
    }
}

impl DerefMut for WriterGuard<'_> {
    fn deref_mut(&mut self) -> &mut Writer {
        &mut self.writer
    }
}
