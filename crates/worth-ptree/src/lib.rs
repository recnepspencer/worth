#![forbid(unsafe_code)]

//! One persistent, copy-on-write B+tree for every ordered structure WORTH
//! keeps: rows, indexes, postings, spatial grids and inverse predicates.
//!
//! A [`PTree`] clones in O(1), reports its length and [`Summary`] in O(1),
//! answers [`range_summary`](PTree::range_summary) in O(log N), and applies
//! an [`edit_batch`](PTree::edit_batch) in one descent that copies each
//! shared node at most once. Every node is allocated through a
//! [`NodeStore`]. Node widths come from a Verus-verified chunk plan
//! (`src/kernel`), which bounds the height by the bit length of the entry
//! count.
//!
//! ```
//! use worth_id::{CommitSeq, RecoveryEpoch, Stamp};
//! use worth_ptree::{CountAndMaxStamp, Edit, HeapNodeStore, PTree};
//!
//! let stamp = |seq| Stamp::new(RecoveryEpoch::FIRST, CommitSeq::new(seq));
//! let mut rows: PTree<u64, Stamp, CountAndMaxStamp> = PTree::new(HeapNodeStore::new());
//! rows.edit_batch((0..1_000).map(|row| Edit::Put(row, stamp(row % 7))));
//! let snapshot = rows.clone();
//! rows.edit_batch([Edit::Put(500, stamp(99)), Edit::Remove(3)]);
//!
//! assert_eq!((rows.len(), snapshot.len()), (999, 1_000));
//! assert_eq!(rows.range_summary(&400..=&600).max_stamp(), Some(stamp(99)));
//! assert_eq!(snapshot.range_summary(&400..=&600).max_stamp(), Some(stamp(6)));
//! assert_eq!(rows.range_summary(&0..=&9).count(), 9);
//! ```

mod edit;
mod error;
mod interval;
mod kernel;
mod node;
mod postings;
mod query;
mod spatial;
mod summary;
mod tree;

pub use edit::Edit;
pub use error::Error;
pub use interval::{IntervalIndex, IntervalSummary};
pub use node::{HeapNodeStore, Node, NodeStore};
pub use postings::Postings;
pub use spatial::{Aabb, BoxSummary, GridKey, SpatialIndex};
pub use summary::{Count, CountAndMaxStamp, Stamped, Summary};
pub use tree::{Iter, PTree};
