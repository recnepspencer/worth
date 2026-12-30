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
mod backing;
mod blobs;
mod checkpoint;
mod children;
pub(crate) use children::ChildDiff;
mod crossings;
mod deferred;
mod departing;
pub use departing::DepartingRow;
mod delta;
mod edge_deltas;
mod edge_store;
mod extend;
mod failure;
pub use failure::{ProducerDefect, ProducerLabel, RefusedProducer, Stop};
mod fault;
mod footprint;
mod heads;
mod naming;
mod part;
mod parts;
mod persist;
mod read_wire;
mod recorded;
mod region_wire;
mod rehearsal;
mod report;
mod rewind;
mod state;
mod target;
pub(crate) mod wave;

pub use report::DerivedReport;

pub(crate) use advance::commit_phase;
pub use checkpoint::{put_heads, take_heads, DerivedHeadWire};
pub(crate) use delta::DerivedDelta;

pub(crate) use fault::signal;
pub use heads::BranchDerived;
pub use heads::DerivedHeads;
pub(crate) use recorded::Read;
pub(crate) use rehearsal::{Gesture, Opening, Rehearsed};
pub(crate) use rewind::rebase_holds;
pub(crate) use state::DerivedState;
pub(crate) use target::Target;
