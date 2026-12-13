//! Asynchronous obligations: work an async node waits on outside the graph.
//!
//! Each async node owns one obligation record saying which attempt is
//! running, which nodes wait on it, and what its four policies ask for:
//! retry with backoff, a timeout, what a changed request does to a running
//! attempt, and how long a stale result may still be served while a new one
//! is fetched. Every transition is a pure function of the record, an event
//! and the clock; the graph turns what it owes into [`Command`]s for the
//! host. Records export as plain data and hydrate back after validation.

mod command;
mod policy;
mod record;
mod table;
mod transfer;

pub use command::{Command, Completion, CompletionToken, ObligationParts, Serving};
pub use policy::{AsyncPolicy, AttemptId, Backoff, RetryLimit, RetryPolicy, Supersede};
pub use record::Phase;
pub(crate) use record::{Event, Record};
pub(crate) use table::{ObligationTable, View};
