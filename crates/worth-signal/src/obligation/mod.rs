//! Asynchronous obligations as plain records and pure transitions.
//!
//! An obligation is work some node waits on outside the graph: a fetch, a
//! long computation. Its record says which attempt is running, who waits on
//! it, and what its four policies ask for: retry with backoff, a timeout,
//! what an invalidation does to a running attempt, and how long a stale
//! value may still be served while it revalidates. Every transition is a
//! pure function of the record, an [`Event`] and the current tick; it
//! returns the [`Command`]s the host must carry out. Records export as plain
//! data and hydrate back after validation.

mod policy;
mod record;
mod table;

pub use policy::{AsyncPolicy, AttemptId, Backoff, ObligationId, RetryPolicy, Supersede, WaiterId};
pub use record::{Command, Event, Outcome, Phase, Serving};
pub use table::{ObligationParts, ObligationTable};
