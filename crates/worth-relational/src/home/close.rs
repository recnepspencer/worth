//! Graceful close: an admission fence, a census of every live holder by
//! role, and a final checkpoint once the census drains. Sessions and pinned
//! snapshots count themselves through a refcounted [`Holder`] that the
//! drop of the transaction or view returns; gestures, subscriptions, blob
//! staging leases and in-flight effects are counted where they already
//! live, so the census never keeps a second ledger of them.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use worth_store::BlobWriter;

use super::Home;
use crate::effects::EffectState;
use crate::Error;

/// The live holders that keep a home from closing, by role.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HolderCensus {
    /// Transactions begun and not yet committed or dropped.
    pub sessions: u64,
    /// Read views not yet dropped.
    pub pinned_snapshots: u64,
    /// Memory-only gesture branches not yet adopted or cancelled.
    pub workspace_gestures: u64,
    pub live_subscriptions: u64,
    /// Blob uploads staged and neither committed nor aborted.
    pub blob_staging_leases: u64,
    /// Effects claimed by this incarnation and not yet settled.
    pub in_flight_effects: u64,
}

impl HolderCensus {
    pub fn total(&self) -> u64 {
        self.sessions
            + self.pinned_snapshots
            + self.workspace_gestures
            + self.live_subscriptions
            + self.blob_staging_leases
            + self.in_flight_effects
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Role {
    Session,
    PinnedSnapshot,
}

/// The fence and the refcounted holder counts.
#[derive(Default)]
pub(crate) struct Admission {
    closing: AtomicBool,
    closed: AtomicBool,
    sessions: AtomicU64,
    snapshots: AtomicU64,
}

impl Admission {
    fn count(&self, role: Role) -> &AtomicU64 {
        match role {
            Role::Session => &self.sessions,
            Role::PinnedSnapshot => &self.snapshots,
        }
    }
}

/// One counted holder; dropping it returns the count.
pub(crate) struct Holder {
    admission: Arc<Admission>,
    role: Role,
}

impl Holder {
    /// Counts a new holder first, then checks the fence, so a close that
    /// raised the fence and found no holder can never race one in.
    pub(crate) fn admit(admission: &Arc<Admission>, role: Role) -> Result<Self, Error> {
        admission.count(role).fetch_add(1, Ordering::SeqCst);
        let holder = Self {
            admission: admission.clone(),
            role,
        };
        if admission.closing.load(Ordering::SeqCst) {
            return Err(Error::HomeClosed);
        }
        Ok(holder)
    }
}

impl Clone for Holder {
    fn clone(&self) -> Self {
        self.admission
            .count(self.role)
            .fetch_add(1, Ordering::SeqCst);
        Self {
            admission: self.admission.clone(),
            role: self.role,
        }
    }
}

impl Drop for Holder {
    fn drop(&mut self) {
        self.admission
            .count(self.role)
            .fetch_sub(1, Ordering::SeqCst);
    }
}

impl Home {
    /// Refuses once the home began closing.
    pub(crate) fn admit(&self) -> Result<(), Error> {
        match self.shared.admission.closing.load(Ordering::SeqCst) {
            true => Err(Error::HomeClosed),
            false => Ok(()),
        }
    }

    pub(crate) fn hold(&self, role: Role) -> Result<Holder, Error> {
        Holder::admit(&self.shared.admission, role)
    }

    /// The live holders of this home now, by role.
    pub fn census(&self) -> Result<HolderCensus, Error> {
        let admission = &self.shared.admission;
        let root = self.root()?;
        let gestures = root
            .branches
            .values()
            .filter(|reference| reference.gesture_of.is_some())
            .count();
        let subscriptions = self.shared.live.lock().map_err(|_| Error::Poisoned)?.len();
        let in_flight = self
            .effects()?
            .iter()
            .filter(|record| {
                matches!(record.state, EffectState::InFlight { incarnation, .. } if incarnation == root.incarnation)
            })
            .count();
        Ok(HolderCensus {
            sessions: admission.sessions.load(Ordering::SeqCst),
            pinned_snapshots: admission.snapshots.load(Ordering::SeqCst),
            workspace_gestures: gestures as u64,
            live_subscriptions: subscriptions as u64,
            blob_staging_leases: self.shared.store.blobs().open_leases() as u64,
            in_flight_effects: in_flight as u64,
        })
    }

    /// Closes the home. The first call raises the admission fence: from
    /// then on no new session, snapshot, gesture, subscription, blob lease
    /// or commit is admitted, while effect settlement still runs so claims
    /// can drain. While any holder is live it refuses with the census
    /// rather than abandon them; once the census is empty it checkpoints,
    /// and the home is closed.
    pub fn close(&self) -> Result<(), Error> {
        let admission = &self.shared.admission;
        admission.closing.store(true, Ordering::SeqCst);
        if admission.closed.load(Ordering::SeqCst) {
            return Ok(());
        }
        let census = self.census()?;
        if census.total() > 0 {
            return Err(Error::HoldersRemain(census));
        }
        self.checkpoint()?;
        admission.closed.store(true, Ordering::SeqCst);
        Ok(())
    }

    /// Whether the home began closing.
    pub fn is_closing(&self) -> bool {
        self.shared.admission.closing.load(Ordering::SeqCst)
    }

    /// Stages a blob upload under a lease the census counts until it is
    /// committed or aborted.
    pub fn stage_blob(&self) -> Result<BlobWriter, Error> {
        self.admit()?;
        Ok(self.shared.store.blobs().writer()?)
    }
}
