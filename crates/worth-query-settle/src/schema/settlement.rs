//! The scope a producer's callback runs in. A producer's inputs are what it
//! read through the `Reads` or
//! [`ProducerReads`](crate::ProducerReads) it was handed: a snapshot it
//! captured is an input nothing tracked, so its answer would outlive a
//! change to it. While a callback runs, every read of a home's snapshots
//! from its thread, or from a helper running a piece of its
//! [`Work`](worth_exec::Work), refuses with [`Error::UnconfinedRead`], and the
//! callback refuses with it even where it handled the refusal.
use worth_exec::HelperThreads;

use crate::Error;

pub struct SettlementConfinement {
    pub(super) helpers: HelperThreads,
}

impl SettlementConfinement {
    pub(crate) fn new() -> Self {
        Self {
            helpers: HelperThreads::default(),
        }
    }

    pub fn track_work(&self, work: worth_exec::Work) -> worth_exec::Work {
        work.reporting(&self.helpers)
    }
    /// A strayed read refuses the callback even if it handled the error.
    pub fn confine<R, E>(
        &self,
        refused: impl FnOnce(Error) -> E,
        callback: impl FnOnce() -> Result<R, E>,
    ) -> Result<R, E> {
        match self.helpers.scoped(callback) {
            (_, true) => Err(refused(Error::UnconfinedRead)),
            (answer, false) => answer,
        }
    }

    pub fn check(&self) -> Result<(), Error> {
        if self.helpers.mark_scope() {
            return Err(Error::UnconfinedRead);
        }
        Ok(())
    }
}
