//! The derived graph's refusals as this crate's: a page that failed to load
//! while a producer read it is the store's own error, never a signal error,
//! so a damaged page refuses the commit exactly as a direct read would.

use crate::Error;

/// The graph's refusal as this crate's.
pub(crate) fn signal(error: worth_signal::Error<Error>) -> Error {
    use worth_signal::Error as Signal;
    Error::Signal(match error {
        Signal::DuplicateGate => Signal::DuplicateGate,
        Signal::TimeOverflow => Signal::TimeOverflow,
        Signal::AttemptExhausted => Signal::AttemptExhausted,
        Signal::SourceRead(store) => return store,
        Signal::Work(stop) => return Error::Exec(stop),
        Signal::UnknownNode { node } => Signal::UnknownNode { node },
        Signal::UnknownSource { source } => Signal::UnknownSource { source },
        Signal::NotAnInput { node } => Signal::NotAnInput { node },
        Signal::StaleStamp { current, presented } => Signal::StaleStamp { current, presented },
        Signal::ClockRegressed { current, presented } => {
            Signal::ClockRegressed { current, presented }
        }
        Signal::Cycle { node } => Signal::Cycle { node },
        Signal::NodeLimit { limit } => Signal::NodeLimit { limit },
        Signal::StaleAttempt { current, presented } => Signal::StaleAttempt { current, presented },
        Signal::NotAsync { node } => Signal::NotAsync { node },
        Signal::DuplicateObligation { node } => Signal::DuplicateObligation { node },
        Signal::InvalidRecord { node } => Signal::InvalidRecord { node },
        Signal::InvalidSettled { node } => Signal::InvalidSettled { node },
        Signal::UnknownSubscriber { subscriber } => Signal::UnknownSubscriber { subscriber },
        Signal::SnapshotMismatch { source } => Signal::SnapshotMismatch { source },
        Signal::WaitCycle => Signal::WaitCycle,
        Signal::ForeignTicket => Signal::ForeignTicket,
    })
}
