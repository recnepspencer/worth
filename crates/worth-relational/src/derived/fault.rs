//! The derived graph's refusals as this crate's: a page that failed to load
//! while a producer read it is the store's own error, never a signal error,
//! so a damaged page refuses the commit exactly as a direct read would.

use crate::Error;

/// The graph's refusal as this crate's.
pub(crate) fn signal(error: impl Into<worth_signal::StoreFault<Error>>) -> Error {
    match error.into() {
        worth_signal::StoreFault::Domain(worth_signal::Error::Work(stop)) => Error::Exec(stop),
        worth_signal::StoreFault::Domain(error) => Error::Signal(error),
        worth_signal::StoreFault::Storage(store) => store,
    }
}
