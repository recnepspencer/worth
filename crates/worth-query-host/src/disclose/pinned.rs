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
use crate::Error;

/// A pinned snapshot's state: the home, the reader, the commit it
/// shows and the view current for the posture it was disclosed under.
pub(crate) struct Pinned {
    pub(crate) core: Arc<Core>,
    pub(crate) reader: Reader,
    branch: BranchId,
    commit: CommitId,
    current: Mutex<Disclosed>,
    /// Rows projected by views this snapshot let go of.
    projected_before: AtomicU64,
}

/// The view a posture discloses the pinned commit through.
struct Disclosed {
    posture: DisclosureFingerprint,
    view: Arc<ReadView>,
}

impl Pinned {
    /// Pins the view `fenced` holds, disclosed under its posture.
    pub(crate) fn new(core: Arc<Core>, fenced: Fenced, reader: Reader) -> Self {
        let Fenced { posture, view } = fenced;
        Self {
            core,
            reader,
            branch: view.branch(),
            commit: view.commit(),
            current: Mutex::new(Disclosed {
                posture,
                view: Arc::new(view),
            }),
            projected_before: AtomicU64::new(0),
        }
    }

    pub(crate) fn branch(&self) -> BranchId {
        self.branch
    }

    pub(crate) fn commit(&self) -> CommitId {
        self.commit
    }

    /// The posture the pinned commit is disclosed under now: the
    /// principal's on the branch, which names the head's relation epoch
    /// when the policy reads relation edges, since the head's edges fence
    /// the pinned commit. A deleted branch leaves nothing to fence it by.
    pub(crate) fn posture(&self) -> Result<DisclosureFingerprint, Error> {
        match self.core.posture(self.reader, self.branch) {
            Err(Error::Relational(refused))
                if matches!(*refused, worth_relational::Error::UnknownBranch(_)) =>
            {
                Err(Error::SnapshotStale {
                    commit: self.commit,
                })
            }
            other => other,
        }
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
            let Fenced { posture, view } = self.refenced()?;
            let retired = std::mem::replace(&mut current.view, Arc::new(view));
            self.projected_before
                .fetch_add(retired.rows_projected(), Ordering::Relaxed);
            current.posture = posture;
        }
        Ok((current.posture, current.view.clone()))
    }

    /// The pinned commit disclosed afresh, fenced by the head's rights now:
    /// refused once the reader may no longer enter the branch.
    fn refenced(&self) -> Result<Fenced, Error> {
        use worth_relational::Error as Rel;
        match self
            .core
            .entered_read(self.branch, self.reader, Some(self.commit))
        {
            Ok(fenced) => Ok(fenced),
            Err(Error::Relational(refused))
                if matches!(*refused, Rel::UnknownCommit(_) | Rel::UnknownBranch(_)) =>
            {
                Err(Error::SnapshotStale {
                    commit: self.commit,
                })
            }
            Err(other) => Err(other),
        }
    }

    /// How many stored rows reads through this snapshot projected. The
    /// count is read even through a poisoned lock: every critical section
    /// replaces the view whole, so the one it holds is consistent.
    pub(crate) fn rows_projected(&self) -> u64 {
        let current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        let held = current.view.rows_projected();
        self.projected_before.load(Ordering::Relaxed) + held
    }
}
