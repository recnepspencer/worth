//! What a running job lends its callback: one snapshot and the work it owns.
use std::marker::PhantomData;

use worth_exec::{ChargedBytes, Work};

use super::{PinnedCore, PinnedSnapshot};
use crate::Error;

/// A running job reads its snapshot, a pinned one or a preview, under the
/// work budget it owns.
pub struct JobContext<'j, P, S = PinnedSnapshot<P>> {
    pub(crate) head: &'j PinnedCore,
    snapshot: &'j S,
    work: &'j Work,
    program: PhantomData<fn(P) -> P>,
}

impl<'j, P, S> JobContext<'j, P, S> {
    pub(crate) fn new(head: &'j PinnedCore, snapshot: &'j S, work: &'j Work) -> Self {
        Self {
            head,
            snapshot,
            work,
            program: PhantomData,
        }
    }

    /// Borrow this run's cancellation token, worker lease and budget together.
    pub fn work(&self) -> &Work {
        self.work
    }

    /// The snapshot the job reads; it never moves under the job.
    pub fn snapshot(&self) -> &S {
        self.snapshot
    }

    /// Fails when the job was cancelled or passed its budget, even if the
    /// refused charge was ignored: either stop ends the job.
    pub fn check_stop(&self) -> Result<(), Error> {
        Ok(self.work.require_running()?)
    }

    /// Charges `units` of work and `bytes` of memory to the job's budget.
    pub fn charge(&self, units: u64, bytes: u64) -> Result<(), Error> {
        Ok(self.work.charge(units, ChargedBytes::new(bytes))?)
    }
}
