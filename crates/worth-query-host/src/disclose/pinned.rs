//! What a pinned snapshot reads through: one commit's rows, disclosed by
//! the principal's authority as it stands now. A snapshot never moves to
//! a later commit, but a revocation reaches it at once: whenever the
//! principal's posture moved since the view was taken, the commit is
//! disclosed afresh, fenced by the current head's rights, before anything
//! is read. A commit that can no longer be fenced (rewound out of its
//! branch, or its branch deleted) refuses every read rather than answering
//! under authority that no longer stands.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use worth_id::{BranchId, CommitId};
use worth_relational::{ReadView, Reader};

use crate::home::{Core, DisclosureFingerprint, Fenced};
use crate::{Error, Unknown};

/// A pinned snapshot's state: the home, the reader, the commit it
/// shows and the view current for the posture it was disclosed under.
pub(crate) struct Pinned {
    pub(crate) core: Arc<Core>,
    pub(crate) reader: Reader,
    /// Whether a posture moved at the head discloses the commit afresh;
    /// never inside a write attempt, which answers under the authority it
    /// began with and is fenced by the transaction instead.
    follows_head: bool,
    current: Mutex<Disclosed>,
    /// Rows disclosed by views this snapshot let go of.
    disclosed_before: AtomicU64,
}

/// The view a posture discloses the pinned commit through.
struct Disclosed {
    posture: DisclosureFingerprint,
    view: Arc<ReadView>,
}

impl Pinned {
    /// Pins the view `fenced` holds, disclosed under its posture until
    /// the principal's posture at the head moves.
    pub(crate) fn new(core: Arc<Core>, fenced: Fenced, reader: Reader) -> Self {
        Self::fenced_by(core, fenced, reader, true)
    }

    /// Pins a write attempt's view of the head it began on, disclosed
    /// under the authority the attempt began with for as long as it lives:
    /// the attempt's transaction, not the head, fences that authority.
    pub(crate) fn in_attempt(core: Arc<Core>, fenced: Fenced, reader: Reader) -> Self {
        Self::fenced_by(core, fenced, reader, false)
    }

    fn fenced_by(core: Arc<Core>, fenced: Fenced, reader: Reader, follows_head: bool) -> Self {
        let Fenced { posture, view } = fenced;
        Self {
            core,
            reader,
            follows_head,
            current: Mutex::new(Disclosed {
                posture,
                view: Arc::new(view),
            }),
            disclosed_before: AtomicU64::new(0),
        }
    }

    /// The held view, read even through a poisoned lock: every critical
    /// section replaces the view whole, and every view this snapshot holds
    /// shows the same commit of the same branch.
    fn held(&self) -> Arc<ReadView> {
        let current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        current.view.clone()
    }

    pub(crate) fn branch(&self) -> BranchId {
        self.held().branch()
    }

    pub(crate) fn commit(&self) -> CommitId {
        self.held().commit()
    }

    /// The posture the pinned commit is disclosed under now: the
    /// principal's on the branch, which names the head's relation epoch
    /// when the policy reads relation edges, since the head's edges fence
    /// the pinned commit. A deleted branch leaves nothing to fence it by.
    pub(crate) fn posture(&self) -> Result<DisclosureFingerprint, Error> {
        if !self.follows_head {
            let current = self.current.lock()?;
            return Ok(current.posture);
        }
        let posture = Unknown::Branch.absent(self.core.posture(self.reader, self.branch()))?;
        posture.ok_or(Error::SnapshotStale {
            commit: self.commit(),
        })
    }

    /// The view every read is answered through: the pinned commit under
    /// the principal's authority now.
    pub(crate) fn view(&self) -> Result<Arc<ReadView>, Error> {
        Ok(self.disclosed()?.1)
    }

    /// The view every read is answered through, with the posture it was
    /// disclosed under: one taken afresh, fenced by the head's rights now,
    /// whenever the principal's posture moved since the held one.
    pub(crate) fn disclosed(&self) -> Result<(DisclosureFingerprint, Arc<ReadView>), Error> {
        let posture = self.posture()?;
        let mut current = self.current.lock()?;
        if current.posture != posture {
            let Fenced { posture, view } = self.refenced(&current.view)?;
            let retired = std::mem::replace(&mut current.view, Arc::new(view));
            self.disclosed_before
                .fetch_add(retired.rows_disclosed(), Ordering::Relaxed);
            current.posture = posture;
        }
        Ok((current.posture, current.view.clone()))
    }

    /// The pinned commit disclosed afresh, fenced by the head's rights now:
    /// refused once the reader may no longer enter the branch.
    fn refenced(&self, held: &ReadView) -> Result<Fenced, Error> {
        let commit = held.commit();
        let opened = (self.core).open_view(held.branch(), self.reader, Some(commit));
        Unknown::Commit
            .absent(opened)?
            .ok_or(Error::SnapshotStale { commit })
    }

    /// How many rows reads through this snapshot disclosed to its reader:
    /// never a hidden row or index candidate, so it is the same however
    /// many rows the reader may not see. The count is read even through a
    /// poisoned lock: every critical section replaces the view whole, so
    /// the one it holds is consistent.
    pub(crate) fn rows_disclosed(&self) -> u64 {
        self.disclosed_before.load(Ordering::Relaxed) + self.held().rows_disclosed()
    }
}
