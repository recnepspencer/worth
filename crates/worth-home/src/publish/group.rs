//! Sealed single-branch actions wait here without holding any lane. A free
//! writer starts immediately. The oldest waiter leads the next cut, so a
//! continuous stream cannot keep the previous leader from returning.

use crate::{posture::notify_all, proposal::Edits};
use std::{
    panic::{catch_unwind, resume_unwind, AssertUnwindSafe},
    sync::{Arc, Condvar, Mutex, PoisonError},
};
use worth_id::{BranchId, CommitId, EntityId};
use worth_store::Store;
use worth_value::Timestamp;

/// One key in use: it stays so while its run, or the preview its run staged, keeps this.
pub(crate) struct KeyHold;

pub(crate) enum PreparedMove {
    Revert(Arc<worth_relational::CommitNode>),
    CherryPick(BranchId, Arc<worth_relational::CommitNode>),
    Signed(BranchId, crate::proposal::Edits, Arc<KeyHold>),
}

impl PreparedMove {
    pub(crate) fn source(&self) -> Option<BranchId> {
        match self {
            Self::Signed(source, ..) | Self::CherryPick(source, _) => Some(*source),
            Self::Revert(_) => None,
        }
    }
}

pub(crate) enum FenceCheck {
    Ordinary,
    Merge {
        source: BranchId,
        head: Option<CommitId>,
        edits: Option<Edits>,
    },
    Replay {
        source: Option<(BranchId, CommitId)>,
        node: Arc<worth_relational::CommitNode>,
        reverting: bool,
    },
    Preview {
        movement: Option<Box<PreparedMove>>,
        base: Arc<worth_relational::DbRoot>,
        invariant_digest: worth_relational::InvariantSetDigest,
        actor: Option<EntityId>,
        preview_at: Timestamp,
    },
}

use crate::{CommitOutcome, Error, Home};
use worth_relational::{Fence, GatePass, GatedOp, Prepared};

pub(crate) struct Submission {
    pub actor: Option<EntityId>,
    pub home: Home,
    pub branch: BranchId,
    pub lease: Option<EntityId>,
    pub prepared: Box<Prepared>,
    /// The overlay `prepared` stored its long fields in, flushed to the
    /// store only once the cut admits the action.
    pub blobs: worth_store::BlobStore,
    pub expected: Option<worth_relational::ExpectedHeadToken>,
    pub requires_time: bool,
    pub lease_deadline: Option<Timestamp>,
    pub fence: Fence,
    pub check: FenceCheck,
}

enum Answer {
    Lead,
    Finished(CommitOutcome),
}
#[derive(Default)]
struct Reply {
    answer: Mutex<Option<Answer>>,
    changed: Condvar,
}
impl Reply {
    fn send(&self, answer: Answer) {
        *self.answer.lock().unwrap_or_else(PoisonError::into_inner) = Some(answer);
        self.changed.notify_one();
    }
    fn wait(&self) -> Answer {
        let mut answer = self.answer.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some(value) = answer.take() {
                return value;
            }
            answer = self
                .changed
                .wait(answer)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

pub(crate) struct Waiting {
    pub action: Submission,
    reply: Arc<Reply>,
    finished: bool,
}
impl Waiting {
    pub(crate) fn finish(mut self, outcome: CommitOutcome) {
        self.reply.send(Answer::Finished(outcome));
        self.finished = true;
    }
}
impl Drop for Waiting {
    fn drop(&mut self) {
        // Only a leader that left without finalizing this reply can
        // strand the caller. Its tentative outcome is not a receipt.
        if !self.finished {
            self.reply
                .send(Answer::Finished(CommitOutcome::Indeterminate(
                    Error::Poisoned,
                )));
        }
    }
}
#[derive(Default)]
struct State {
    busy: bool,
    blocked: usize,
    waiting: Vec<Waiting>,
}
#[derive(Default)]
pub(crate) struct Queue {
    state: Mutex<State>,
    space: Condvar,
}

struct Leader<'a>(&'a Queue);
impl Drop for Leader<'_> {
    fn drop(&mut self) {
        let mut state = self.0.state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(next) = state.waiting.first() {
            next.reply.send(Answer::Lead);
        } else {
            state.busy = false;
        }
    }
}
impl Home {
    /// Sealed actions waiting for admission, including those waiting for
    /// queue space and excluding the current flush.
    pub fn queued_commits(&self) -> usize {
        let state = self
            .shared
            .group
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        state.waiting.len() + state.blocked
    }
    pub(crate) fn submit<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        action: Submission,
    ) -> CommitOutcome {
        // Install deliveries in publication order, but call user code only
        // once all lanes, replies and leadership have left scope. A wake
        // can synchronously submit another action, or unwind its caller.
        let mut wakes = Vec::new();
        match catch_unwind(AssertUnwindSafe(|| {
            self.admit_group(pass, action, &mut wakes)
        })) {
            Ok(outcome) => {
                notify_all(wakes);
                outcome
            }
            Err(failure) => {
                // Previous cuts still owe their wakes. Preserve the original
                // failure even if a subscriber also unwinds.
                drop(catch_unwind(AssertUnwindSafe(|| notify_all(wakes))));
                resume_unwind(failure)
            }
        }
    }
    fn admit_group<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        action: Submission,
        wakes: &mut Vec<worth_signal::Wakes>,
    ) -> CommitOutcome {
        let queue = &self.shared.group;
        let mut state = queue.state.lock().unwrap_or_else(PoisonError::into_inner);
        while state.waiting.len() == Store::MAX_BATCH_RECORDS {
            state.blocked += 1;
            state = queue
                .space
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
            state.blocked -= 1;
        }
        if !state.busy {
            state.busy = true;
            drop(state);
            let _leader = Leader(queue);
            return self.publish_one(pass, action, wakes);
        }
        let reply = Arc::new(Reply::default());
        state.waiting.push(Waiting {
            action,
            reply: reply.clone(),
            finished: false,
        });
        drop(state);
        match reply.wait() {
            Answer::Finished(answer) => return answer,
            Answer::Lead => {}
        }
        let _leader = Leader(queue);
        let mut group = {
            let mut state = queue.state.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::take(&mut state.waiting)
        };
        queue.space.notify_all();
        // Only reorder consecutive lease-only requests. Equal subjects
        // retain FIFO order so the first successful CAS wins.
        for leases in group.split_mut(|w| w.action.lease.is_none()) {
            leases.sort_by_key(|w| w.action.lease);
        }
        let branches: Vec<_> = group.iter().map(|w| w.action.branch).collect();
        match self.lanes(&branches) {
            Ok(lanes) => self.publish_group(pass, &lanes, group, wakes),
            Err(error) => {
                for waiting in group {
                    waiting.finish(CommitOutcome::ProvenNoEffect(error.clone()));
                }
            }
        }
        match reply.wait() {
            Answer::Finished(answer) => answer,
            Answer::Lead => CommitOutcome::Indeterminate(Error::Poisoned),
        }
    }
}

impl Submission {
    pub(crate) fn details(&mut self) -> super::Details {
        let (derived, mut stages, affected) = self.prepared.take_details();
        stages.push(worth_relational::CommitStage::CompareAndSwapRoot);
        super::Details {
            unchanged_head: None,
            derived,
            stages,
            affected,
            spends: self.prepared.take_spends(),
        }
    }
}
