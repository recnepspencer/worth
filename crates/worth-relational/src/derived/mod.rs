//! Tier-one derived outputs, kept current by one long-lived `worth-signal`
//! graph per branch head.
//!
//! The graph's one row source is the head's own paged row tree: no row is
//! copied. Each declaration has one node per entity of its table, declared
//! when the entity is created and removed when it is deleted. A producer
//! reads through [`DerivedReads`], so the graph records exactly what it
//! read — other entities through pointers, absent rows, whole clusters —
//! and a commit re-evaluates exactly the producers whose reads it touched.
//! Outputs are materialized as rows in later phases of the same commit, so
//! a chain of outputs settles within the commit and stops where an output
//! recomputes equal.
//!
//! The graph forks with its branch in O(1), retains with each commit for
//! undo, and is persisted at a checkpoint as a paged tree of settled parts
//! keyed by target, rewritten only where targets changed, that a reopened
//! home hydrates on first use with no producer run. An undo, redo or
//! fast-forward to a commit whose graph was let go hydrates the moved rows
//! from the head's own graph, settling again only what the move changed.

mod advance;
mod checkpoint;
mod fault;
mod footprint;
mod heads;
mod naming;
mod parts;
mod persist;
mod probes;
mod report;
mod rewind;
mod state;

pub use report::DerivedReport;

pub(crate) use advance::commit_phase;
pub(crate) use checkpoint::{put_heads, repointed, take_heads, HeadWire};
pub(crate) use fault::signal;
pub(crate) use heads::{BranchDerived, DerivedHeads};
pub(crate) use rewind::rebase_holds;
pub(crate) use state::{blob_ref, decl_numbers, DerivedState, Target};
