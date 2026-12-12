//! Sealed single-branch actions wait here without holding any lane. A free
//! writer starts immediately. The oldest waiter leads the next cut, so a
//! continuous stream cannot keep the previous leader from returning.

use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use worth_id::{BranchId, EntityId};
use worth_store::Store;
use worth_value::Timestamp;

use super::posture::PostureWakes;
use super::publish::Decision;
use super::{CommitOutcome, Home};
use crate::commit::{DbRoot, Observations};
use crate::lifecycle::{Fence, GatePass, GatedOp};
use crate::Error;

pub(super) struct Submission {
    pub branch: BranchId,
    pub lease: Option<EntityId>,
    pub observations: Observations,
    pub lease_deadline: Option<Timestamp>,
    pub fence: Fence,
    pub decide: Box<dyn Fn(&DbRoot) -> Result<Decision, Error> + Send>,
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

pub(super) struct Waiting {
    pub action: Submission,
    reply: Arc<Reply>,
    pub outcome: Option<CommitOutcome>,
    finished: bool,
}

impl Waiting {
    pub(super) fn finish(mut self) {
        let outcome = self
            .outcome
            .take()
            .unwrap_or(CommitOutcome::Indeterminate(Error::Poisoned));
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
pub(super) struct Queue {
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

    pub(super) fn submit<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        action: Submission,
    ) -> CommitOutcome {
        // Install deliveries in publication order, but call user code only
        // once all lanes, replies and leadership have left scope. A wake
        // can synchronously submit another action, or unwind its caller.
        let mut wakes = PostureWakes::default();
        match catch_unwind(AssertUnwindSafe(|| {
            self.admit_group(pass, action, &mut wakes)
        })) {
            Ok(outcome) => {
                wakes.notify();
                outcome
            }
            Err(failure) => {
                // Previous cuts still owe their wakes. Preserve the original
                // failure even if a subscriber also unwinds.
                drop(catch_unwind(AssertUnwindSafe(|| wakes.notify())));
                resume_unwind(failure)
            }
        }
    }

    fn admit_group<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        action: Submission,
        wakes: &mut PostureWakes,
    ) -> CommitOutcome {
        if self.is_voter() {
            return self.publish_one(pass, action, wakes);
        }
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
            outcome: None,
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
                for mut waiting in group {
                    waiting.outcome = Some(CommitOutcome::ProvenNoEffect(error.clone()));
                    waiting.finish();
                }
            }
        }
        match reply.wait() {
            Answer::Finished(answer) => answer,
            Answer::Lead => CommitOutcome::Indeterminate(Error::Poisoned),
        }
    }
}
