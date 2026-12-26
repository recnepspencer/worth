//! The one way this crate refuses.

use std::convert::Infallible;
use std::fmt;

use worth_id::Stamp;

use crate::ids::{NodeId, SourceId};
use crate::time::Tick;

/// Why a graph or delivery window refused an operation.
/// A refused operation changes nothing, except that settlement keeps the
/// nodes it settled before work ran out.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    DuplicateGate,
    TimeOverflow,
    AttemptExhausted,
    UnknownNode {
        node: NodeId,
    },
    UnknownSource {
        source: SourceId,
    },
    NotAnInput {
        node: NodeId,
    },
    StaleStamp {
        current: Stamp,
        presented: Stamp,
    },
    ClockRegressed {
        current: Tick,
        presented: Tick,
    },
    /// Evaluating `node` needed its own output.
    Cycle {
        node: NodeId,
    },
    NodeLimit {
        limit: usize,
    },
    /// The settling work was cancelled or ran out of budget.
    Work(worth_exec::Error),
    /// A settlement named an attempt the obligation has moved past.
    StaleAttempt {
        current: Option<u64>,
        presented: u64,
    },
    /// `node` is not an async node, so it has no obligation.
    NotAsync {
        node: NodeId,
    },
    /// One hydration carried two records for `node`, or a declared node
    /// would produce a key `node` already produces (or, naming its own
    /// next id, a key its declaration names twice).
    DuplicateObligation {
        node: NodeId,
    },
    /// A hydrated obligation record contradicts itself or the graph.
    InvalidRecord {
        node: NodeId,
    },
    /// Hydrated settled parts for `node` contradict themselves, the graph
    /// or its rows.
    InvalidSettled {
        node: NodeId,
    },
    UnknownSubscriber {
        subscriber: u64,
    },
    /// A commit's row snapshot for `source` contradicts its row changes or
    /// the commit stamp: a written row not stamped with the commit, a
    /// removed row still present, a row stamped after the commit, or rows
    /// that moved with no change named.
    SnapshotMismatch {
        source: SourceId,
    },
    /// Waiting for a flight that itself waits for the caller: the wait could
    /// never end, so it did not begin.
    WaitCycle,
}

/// Either a signal refusal or a failure reading from the backing row store `E`.
/// Splitting storage faults out avoids variant-by-variant copying across
/// store error types.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StoreFault<E = Infallible> {
    /// A graph refusal; the backing row store did not fail.
    Domain(Error),
    /// Reading a row snapshot failed in its store. The operation that read
    /// it refused as a whole: a settlement keeps every node as it was
    /// before the call, and the failure is never taken for a missing row.
    Storage(E),
}

impl From<worth_exec::Error> for Error {
    fn from(error: worth_exec::Error) -> Self {
        Self::Work(error)
    }
}

impl<E> From<Error> for StoreFault<E> {
    fn from(error: Error) -> Self {
        Self::Domain(error)
    }
}

impl<E> From<worth_exec::Error> for StoreFault<E> {
    fn from(error: worth_exec::Error) -> Self {
        Self::Domain(Error::Work(error))
    }
}

impl From<StoreFault<Infallible>> for Error {
    fn from(fault: StoreFault<Infallible>) -> Self {
        match fault {
            StoreFault::Domain(error) => error,
            StoreFault::Storage(never) => match never {},
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateGate => formatter.write_str("a signal allows one predicate and one time policy"),
            Self::TimeOverflow => formatter.write_str("the next clock boundary is not representable"),
            Self::AttemptExhausted => formatter.write_str("no attempt identities remain"),
            Self::UnknownNode { node } => write!(formatter, "{node} is not in this graph; use an id this graph returned"),
            Self::UnknownSource { source } => {
                write!(formatter, "source {source:?} is not in this graph; use an id this graph returned")
            }
            Self::NotAnInput { node } => {
                write!(formatter, "{node} is derived and cannot be set; set the inputs it reads instead")
            }
            Self::StaleStamp { current, presented } => write!(
                formatter,
                "commit stamp {presented:?} is not after the graph revision {current:?}; commit with a newer stamp",
            ),
            Self::ClockRegressed { current, presented } => write!(
                formatter,
                "the clock cannot move back from {current:?} to {presented:?}; advance it monotonically",
            ),
            Self::Cycle { node } => {
                write!(formatter, "{node} depends on its own output; break the cycle through an input")
            }
            Self::NodeLimit { limit } => write!(formatter, "a graph holds at most {limit} nodes"),
            Self::Work(error) => write!(formatter, "settlement stopped: {error}"),
            Self::StaleAttempt { current, presented } => write!(
                formatter,
                "attempt {presented} is no longer current (current: {current:?}); drop its result",
            ),
            Self::NotAsync { node } => {
                write!(formatter, "{node} is not an async node; complete or hydrate only async nodes")
            }
            Self::DuplicateObligation { node } => write!(
                formatter,
                "{node} was given one obligation twice, a record or a produced key; hydrate each node and produce each key once",
            ),
            Self::InvalidRecord { node } => write!(
                formatter,
                "the obligation record of {node} contradicts itself or the graph; hydrate only exported records",
            ),
            Self::InvalidSettled { node } => write!(
                formatter,
                "the settled parts of {node} contradict themselves, the graph or its rows; hydrate only parts exported for the same declarations and rows",
            ),
            Self::UnknownSubscriber { subscriber } => {
                write!(formatter, "subscriber {subscriber} is not subscribed to this window")
            }
            Self::SnapshotMismatch { source } => write!(
                formatter,
                "the row snapshot of source {source:?} does not match its row changes; stamp written rows with the commit stamp and name every changed key",
            ),
            Self::WaitCycle => formatter.write_str("the flight waits for this caller, so the caller cannot wait for it"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        if let Self::Work(error) = self {
            return Some(error);
        }
        None
    }
}

impl<E: fmt::Display> fmt::Display for StoreFault<E> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Domain(error) => error.fmt(formatter),
            Self::Storage(error) => write!(
                formatter,
                "reading a row snapshot failed: {error}; the graph is as it was before the call",
            ),
        }
    }
}

impl<E: fmt::Debug + fmt::Display> std::error::Error for StoreFault<E> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        if let Self::Domain(error) = self {
            return Some(error);
        }
        None
    }
}
