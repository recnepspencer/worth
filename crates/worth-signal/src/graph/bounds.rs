//! The bounds a settling graph's type parameters meet, each named once.
//!
//! Every trait here is implemented for every type meeting its bounds, so a
//! caller never implements one: `K: GraphKey` says exactly
//! `K: Ord + Clone + Send + Sync`, and the compiler knows it wherever the
//! bound is written. A graph's keys, values and rows are bounded separately
//! because Rust carries a trait's supertraits to its users but not bounds
//! on the trait's other parameters.

use worth_ptree::{CountAndMaxStamp, NodeStore, Stamped};

/// A row key: ordered, so sources keep it in a tree, and shared across the
/// workers a wave runs on.
// v2-guard: law-trait
pub trait GraphKey: Ord + Clone + Send + Sync {}

impl<K: Ord + Clone + Send + Sync> GraphKey for K {}

/// A node output: compared to cut off unchanged results, and shared across
/// the workers a wave runs on.
// v2-guard: law-trait
pub trait GraphValue: Clone + PartialEq + Send + Sync {}

impl<V: Clone + PartialEq + Send + Sync> GraphValue for V {}

/// A source row, stamped with the commit that wrote it, and shared across
/// the workers a wave runs on.
// v2-guard: law-trait
pub trait GraphRow: Stamped + Clone + PartialEq + Send + Sync {}

impl<R: Stamped + Clone + PartialEq + Send + Sync> GraphRow for R {}

/// Where a source's rows of `R` keyed by `K` live, shareable across the
/// workers a wave runs on.
// v2-guard: law-trait
pub trait GraphStore<K, R>:
    NodeStore<K, R, CountAndMaxStamp, Handle: Send + Sync, Error: Send> + Clone + Send + Sync
{
}

impl<K, R, N> GraphStore<K, R> for N where
    N: NodeStore<K, R, CountAndMaxStamp, Handle: Send + Sync, Error: Send> + Clone + Send + Sync
{
}
