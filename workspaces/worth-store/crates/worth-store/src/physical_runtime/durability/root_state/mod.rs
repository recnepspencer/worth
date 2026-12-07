//! The truth status of a root generation.
//!
//! A [`CommittedRoot`] is durable through the WAL: it reconstructs from the
//! materialized root below it plus the WAL tail, while its dirty pages and
//! manifest blocks may still be resident awaiting checkpoint flush. A
//! [`MaterializedRoot`] has its data pages, manifest blocks and root selector
//! synchronized on media. The two are distinct sealed types: work that reads
//! media in place of the WAL accepts only a materialized root.
//!
//! [`SuccessorRootTransition`] is the one path by which a new materialized
//! root comes into being, and [`DurableLineageLiveness`] is the counted index
//! of root generations a durable pin still holds.

mod committed_root;
mod lineage_liveness;
mod materialized_admission;
mod materialized_root;
mod namespace_evidence;
mod successor_transition;

pub use committed_root::CommittedRoot;
pub(in crate::physical_runtime) use lineage_liveness::DurableLineageLiveness;
pub use materialized_admission::{
    plan_extent_copy, truncate_wal_below, ExtentCopySourceRoot, WalTruncationBound,
};
pub use materialized_root::MaterializedRoot;
#[cfg(test)]
pub(crate) use namespace_evidence::inline_type_budget;
pub(in crate::physical_runtime) use namespace_evidence::{
    PhysicalRootNamespaceDurabilityEvidence, SynchronizedRootLineage,
};
pub(in crate::physical_runtime) use successor_transition::{
    SuccessorRootTransition, SuccessorRootTransitionDenial,
};
