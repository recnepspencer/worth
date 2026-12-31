//! What a running job lends its callback: one snapshot and the work it owns.
use std::marker::PhantomData;

use worth_exec::Work;

use super::{PinnedCore, PinnedSnapshot};

/// A running job reads its snapshot, a pinned one or a preview, under the
/// work budget it owns.
pub(crate) struct JobContext<'j, P, S = PinnedSnapshot<P>> {
    pub(crate) head: &'j PinnedCore,
    work: &'j Work,
    program: PhantomData<fn(P, S) -> (P, S)>,
}

impl<'j, P, S> JobContext<'j, P, S> {
    pub(crate) fn new(head: &'j PinnedCore, _snapshot: &'j S, work: &'j Work) -> Self {
        Self {
            head,
            work,
            program: PhantomData,
        }
    }

    /// Borrow this run's cancellation token, worker lease and budget together.
    pub fn work(&self) -> &Work {
        self.work
    }
}
