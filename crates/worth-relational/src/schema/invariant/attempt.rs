//! One callback's run under a request's work: the first charge or read that
//! fails is the answer, whatever the callback returns.

use std::cell::Cell;

use worth_exec::{ChargedBytes, Work};

use crate::Error;

/// A rule, invariant or gate while it decides. It keeps the first refusal
/// the callback met, so a stop or an unreadable row can be reported neither
/// as a violation nor as consent.
pub(crate) struct Attempt<'w> {
    work: &'w Work,
    failure: Cell<Option<Error>>,
}

impl<'w> Attempt<'w> {
    /// Refuses at once when `work` was already stopped.
    pub(crate) fn begin(work: &'w Work) -> Result<Self, Error> {
        work.checkpoint()?;
        Ok(Self {
            work,
            failure: Cell::new(None),
        })
    }

    /// Charges `units` to the request; zero only asks whether it stopped.
    pub(crate) fn charge(&self, units: u64) -> Result<(), Error> {
        self.step(|| Ok(self.work.charge(units, ChargedBytes::ZERO)?))
    }

    /// Runs one read. After a failure every later step answers that failure.
    pub(crate) fn step<T>(&self, step: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
        if let Some(error) = self.failure.take() {
            self.failure.set(Some(error.clone()));
            return Err(error);
        }
        step().inspect_err(|error| self.failure.set(Some(error.clone())))
    }

    /// The callback's `answer`, unless a step of it failed.
    pub(crate) fn conclude<T>(self, answer: T) -> Result<T, Error> {
        match self.failure.into_inner() {
            Some(error) => Err(error),
            None => Ok(answer),
        }
    }
}
