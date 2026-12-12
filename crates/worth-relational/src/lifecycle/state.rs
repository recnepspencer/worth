//! Where a home stands in its lifecycle, the holders that keep it from
//! closing, and the admission cell that counts them: sessions and pinned
//! snapshots count themselves through a refcounted [`Holder`] that the drop
//! of the transaction or view returns.

use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;

use super::stage::Fence;
use crate::Error;

/// Where a home stands. It only ever advances, in this order.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum HomeLifecycle {
    /// Admits everything.
    Open,
    /// The close raised its fence: only drains, the writer's maintenance
    /// and the close itself are admitted while the holders drain.
    Closing,
    /// The census drained and nothing publishes; the final checkpoint has
    /// not finished yet, and a retried close resumes from here.
    Sealed,
    /// Sealed and checkpointed.
    Closed,
}

impl HomeLifecycle {
    pub const ALL: &'static [Self] = &[Self::Open, Self::Closing, Self::Sealed, Self::Closed];

    const fn rank(self) -> u8 {
        match self {
            Self::Open => 0,
            Self::Closing => 1,
            Self::Sealed => 2,
            Self::Closed => 3,
        }
    }

    /// The state whose rank the admission cell holds. The cell only ever
    /// holds a rank [`rank`](Self::rank) produced, so every rank past
    /// `Sealed`'s is `Closed`'s.
    const fn of_rank(rank: u8) -> Self {
        match rank {
            0 => Self::Open,
            1 => Self::Closing,
            2 => Self::Sealed,
            _ => Self::Closed,
        }
    }
}

/// The live holders that keep a home from closing, by role.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HolderCensus {
    /// Transactions begun and not yet committed or dropped, and front-door
    /// sessions ([`Home::hold_session`](crate::Home::hold_session)) not yet
    /// dropped.
    pub sessions: u64,
    /// Read views not yet dropped.
    pub pinned_snapshots: u64,
    /// Memory-only gesture branches not yet adopted or cancelled.
    pub workspace_gestures: u64,
    pub live_subscriptions: u64,
    /// In-process blob writers and pins, excluding parked uploads.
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

/// The home's lifecycle state and the refcounted holder counts.
#[derive(Default)]
pub(crate) struct Admission {
    /// The rank of the home's [`HomeLifecycle`]; only ever raised.
    state: AtomicU8,
    pub(crate) leader: std::sync::OnceLock<super::LeaderAdmission>,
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

    /// How many holders of `role` are live.
    pub(crate) fn holders(&self, role: Role) -> u64 {
        self.count(role).load(Ordering::SeqCst)
    }

    /// Where the home stands now.
    pub(crate) fn state(&self) -> HomeLifecycle {
        HomeLifecycle::of_rank(self.state.load(Ordering::SeqCst))
    }

    /// Advances the home to `to`; a state it already passed stays passed.
    pub(crate) fn advance(&self, to: HomeLifecycle) {
        self.state.fetch_max(to.rank(), Ordering::SeqCst);
    }
}

/// One counted holder; dropping it returns the count.
pub(crate) struct Holder {
    admission: Arc<Admission>,
    role: Role,
}

impl Holder {
    /// A transaction view may outlive its session, including during drain.
    pub(crate) fn snapshot(&self) -> Self {
        let role = Role::PinnedSnapshot;
        self.admission.count(role).fetch_add(1, Ordering::SeqCst);
        Self {
            admission: self.admission.clone(),
            role,
        }
    }

    /// Counts a new holder first, then checks `fence` against the state,
    /// so a close that raised its fence and found no holder can never race
    /// one in.
    pub(crate) fn admit(
        admission: &Arc<Admission>,
        role: Role,
        fence: Fence,
    ) -> Result<Self, Error> {
        admission.count(role).fetch_add(1, Ordering::SeqCst);
        let holder = Self {
            admission: admission.clone(),
            role,
        };
        if !fence.admits(admission.state()) {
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
