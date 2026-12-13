//! Derived outputs settle against a branch's own paged row tree.
//! A live head forks its signal graph. A checkpoint records settled
//! targets, their output keys and the reverse index of point and range
//! dependencies. Cold edits declare only the affected subgraph, then
//! replace the changed records and postings on shared tree paths.
//!
//! Materialization and recovery use the same private phase stamps.
//! Each commit carries the changed read sets even on equal outputs.
//! History stores reversible changes, so a move needs no producer calls.

mod advance;
mod checkpoint;
mod deferred;
mod delta;
mod fault;
mod footprint;
mod heads;
mod naming;
mod parts;
mod persist;
mod postings;
mod probes;
mod report;
mod rewind;
mod state;
mod subscriptions;
mod subset;
mod watch_wire;
mod wave;

pub use report::DerivedReport;

pub(crate) use advance::commit_phase;
pub use checkpoint::{put_heads, take_heads, HeadWire};
pub(crate) use delta::DerivedDelta;
pub(crate) use fault::signal;
pub(crate) use heads::BranchDerived;
pub use heads::DerivedHeads;
pub(crate) use rewind::rebase_holds;
pub use state::decl_numbers;
pub(crate) use state::{blob_ref, DerivedState, Target};
