//! The scope a producer's callback runs in. A producer's inputs are what it
//! read through the [`Confined`](crate::Confined) or
//! [`ProducerReads`](crate::ProducerReads) it was handed: a snapshot it
//! captured is an input nothing tracked, so its answer would outlive a
//! change to it. While a callback runs, every read of a home's snapshots
//! from its thread, or from a helper running a piece of its
//! [`Work`](crate::Work), refuses with [`Error::UnconfinedRead`], and the
//! callback refuses with it even where it handled the refusal.
use worth_exec::HelperThreads;

use crate::Error;

#[derive(Default)]
pub(crate) struct Settlement {
    pub(crate) helpers: HelperThreads,
}

impl Settlement {
    /// A strayed read refuses the callback even if it handled the error.
    pub(crate) fn confine<R, E>(
        &self,
        refused: impl FnOnce(Error) -> E,
        callback: impl FnOnce() -> Result<R, E>,
    ) -> Result<R, E> {
        match self.helpers.scoped(callback) {
            (_, true) => Err(refused(Error::UnconfinedRead)),
            (answer, false) => answer,
        }
    }

    pub(crate) fn check(&self) -> Result<(), Error> {
        if self.helpers.mark_scope() {
            return Err(Error::UnconfinedRead);
        }
        Ok(())
    }
}
