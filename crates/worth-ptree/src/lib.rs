#![forbid(unsafe_code)]

//! One persistent, copy-on-write B+tree for every ordered structure WORTH
//! keeps: rows, indexes, postings, spatial grids, inverse predicates and regions.
//!
//! A [`PTree`] clones in O(1), reports its length and [`Summary`] in O(1),
//! answers [`range_summary`](PTree::range_summary) in O(log N), and applies
//! an [`edit_batch`](PTree::edit_batch) in one descent that copies each
//! touched node once. Its nodes live in a [`NodeStore`]: an edit builds
//! [`Resident`](Link::Resident) nodes, [`flush`](PTree::flush) persists
//! exactly those, and a flushed tree holds only [`Cold`](Link::Cold) store
//! handles, so every read that may load a node returns the store's error.
//! Node widths come from a Verus-verified chunk plan (`src/kernel`), which
//! bounds the height by the bit length of the entry count.
//!
//! ```
//! use worth_id::{CommitSeq, RecoveryEpoch, Stamp};
//! use worth_ptree::{CountAndMaxStamp, Edit, HeapNodeStore, PTree};
//!
//! let stamp = |seq| Stamp::new(RecoveryEpoch::FIRST, CommitSeq::new(seq));
//! let empty: PTree<u64, Stamp, CountAndMaxStamp> = PTree::new(HeapNodeStore::new());
//! let Ok(rows) = empty.edit_batch((0..1_000).map(|row| Edit::Put(row, stamp(row % 7))));
//! let Ok(snapshot) = rows.flush();
//! let Ok(rows) = snapshot.edit_batch([Edit::Put(500, stamp(99)), Edit::Remove(3)]);
//!
//! assert_eq!((rows.len(), snapshot.len()), (999, 1_000));
//! assert!(snapshot.root_handle().is_some() && rows.root_handle().is_none());
//! assert_eq!(rows.range_summary(&400..=&600).map(|s| s.max_stamp()), Ok(Some(stamp(99))));
//! assert_eq!(snapshot.range_summary(&400..=&600).map(|s| s.max_stamp()), Ok(Some(stamp(6))));
//! assert_eq!(rows.get(&3).map(|found| found.is_none()), Ok(true));
//! ```

mod diff;
mod edit;
mod error;
mod flush;
mod folded;
mod interval;
mod iter;
mod kernel;
mod node;
mod postings;
mod query;
mod rebalance;
mod region;
mod spatial;
mod store;
mod summary;
mod tree;

pub use edit::Edit;
pub use error::Error;
pub use folded::Folded;
pub use interval::{Interval, IntervalEdit, IntervalIndex, IntervalSummary};
pub use iter::Iter;
pub use node::{Child, Link, Node, NodeBody, NodeId};
pub use postings::Postings;
pub use query::RangeCursor;
pub use region::{Crossing, RegionCover, RegionEdit, RegionIndex, RegionLaw};
pub use spatial::{Aabb, BoxSummary, GridKey, SpatialEdit, SpatialIndex, SpatialStats};
pub use store::{HeapNodeStore, HeapPage, NodeStore};
pub use summary::{Count, CountAndMaxStamp, Stamped, Summary};
pub use tree::{Eviction, PTree, ValueRef};
