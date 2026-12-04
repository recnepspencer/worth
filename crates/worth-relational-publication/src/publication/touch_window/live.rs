//! Observations of the exact settled envelope, without another retained history.
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use worth_relational_branch::internal_port::history::data::positioned_canonical_commit::PositionedCanonicalCommit;

use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::descriptive_touches::RelationalDescriptiveTouch;

use super::{BranchId, CommitId, CommitTouchInterest, PatchStreamPosition};

#[derive(Clone, Copy)]
pub struct CommitTouchPublication<'a>(&'a PositionedCanonicalCommit);

impl<'a> CommitTouchPublication<'a> {
    pub fn position(self) -> PatchStreamPosition {
        self.0.position()
    }

    pub fn commit(self) -> CommitId {
        self.0.envelope().commit.commit_id
    }

    pub fn branch(self) -> &'a BranchId {
        &self.0.envelope().commit.branch_id
    }

    pub fn first_parent(self) -> Option<CommitId> {
        self.0.envelope().commit.parents.first().copied()
    }

    pub fn touches(self) -> Option<&'a [RelationalDescriptiveTouch]> {
        self.0.envelope().descriptive_touches().exact_touches()
    }

    pub fn index_row_touches(self) -> Option<&'a [RelationalDescriptiveTouch]> {
        self.0.envelope().index_row_touches()
    }

    pub fn matches(self, interest: CommitTouchInterest<'_>) -> bool {
        if matches!(interest, CommitTouchInterest::EveryCommit(_)) {
            return true;
        }
        self.touches().is_none_or(|touches| {
            touches
                .iter()
                .any(|touch| super::matching::matches_touch(interest, touch))
        })
    }
}

type Listener = dyn Fn(CommitTouchPublication<'_>) + Send + Sync;

#[derive(Default)]
pub(crate) struct CommitTouchListeners(OnceLock<Mutex<Vec<Weak<Listener>>>>);

impl CommitTouchListeners {
    pub(super) fn insert(&self, listener: &Arc<Listener>) {
        let mut listeners = self
            .0
            .get_or_init(Mutex::default)
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        listeners.retain(|listener| listener.strong_count() != 0);
        listeners.push(Arc::downgrade(listener));
    }

    pub(crate) fn publish(&self, positioned: &PositionedCanonicalCommit) {
        let Some(listeners) = self.0.get() else {
            return;
        };
        let active = {
            let mut listeners = listeners.lock().unwrap_or_else(PoisonError::into_inner);
            let mut active = Vec::new();
            listeners.retain(|listener| {
                if let Some(listener) = listener.upgrade() {
                    active.push(listener);
                    true
                } else {
                    false
                }
            });
            active
        };
        for listener in active {
            // Observers cannot turn an already terminal settlement into a panic.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                listener(CommitTouchPublication(positioned))
            }));
        }
    }
}
