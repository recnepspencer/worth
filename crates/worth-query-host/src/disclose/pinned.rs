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

use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::ReadView;

use crate::home::{Core, DisclosureFingerprint};
use crate::Error;

/// A pinned snapshot's state: the home, the principal, the commit it
/// shows and the view current for the posture it was disclosed under.
pub(crate) struct Pinned {
    pub(crate) core: Arc<Core>,
    pub(crate) principal: EntityId,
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
    /// Pins `view`, which was taken under `posture` or a later one: the
    /// posture is read before the view, so a change between the two moves
    /// the next read again rather than never.
    pub(crate) fn new(
        core: Arc<Core>,
        (posture, view): (DisclosureFingerprint, ReadView),
        principal: EntityId,
    ) -> Self {
        Self {
            core,
            principal,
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

    /// The principal's authority posture on the snapshot's branch now,
    /// apart from any data.
    pub(crate) fn authority(&self) -> Result<DisclosureFingerprint, Error> {
        self.core.posture(self.principal, self.branch)
    }

    /// The posture the pinned commit is disclosed under now: the
    /// authority, bound to the branch's current head when the policy reads
    /// relation edges, since the head's edges fence the pinned commit. A
    /// deleted branch leaves nothing to fence it by.
    pub(crate) fn posture(&self) -> Result<DisclosureFingerprint, Error> {
        match self.core.live_posture(self.principal, self.branch) {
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
        let posture = self.posture()?;
        let mut current = self.current.lock()?;
        if current.posture != posture {
            let view = self.refenced()?;
            let retired = std::mem::replace(&mut current.view, Arc::new(view));
            self.projected_before
                .fetch_add(retired.rows_projected(), Ordering::Relaxed);
            current.posture = posture;
        }
        Ok(current.view.clone())
    }

    /// The pinned commit disclosed afresh, fenced by the head's rights now.
    fn refenced(&self) -> Result<ReadView, Error> {
        use worth_relational::Error as Rel;
        match self
            .core
            .rel
            .view(self.branch, self.principal, Some(self.commit))
        {
            Ok(view) => Ok(view),
            Err(Rel::UnknownCommit(_) | Rel::UnknownBranch(_)) => Err(Error::SnapshotStale {
                commit: self.commit,
            }),
            Err(other) => Err(other.into()),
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
