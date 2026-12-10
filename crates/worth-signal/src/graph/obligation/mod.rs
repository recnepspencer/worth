//! Asynchronous obligations: work an async node waits on outside the graph.
//!
//! Each async node owns one obligation record saying which attempt is
//! running, which nodes wait on it, and what its four policies ask for:
//! retry with backoff, a timeout, what a changed request does to a running
//! attempt, and how long a stale result may still be served while a new one
//! is fetched. Every transition is a pure function of the record, an event
//! and the clock; the graph turns what it owes into [`Command`]s for the
//! host. Records export as plain data and hydrate back after validation.

mod policy;
mod record;
mod table;
mod transfer;

pub use policy::{AsyncPolicy, AttemptId, Backoff, RetryPolicy, Supersede};
pub use record::Phase;
pub(crate) use record::{Event, Record};
pub use table::{Command, Completion, ObligationParts, Serving};
pub(crate) use table::{ObligationTable, View};
