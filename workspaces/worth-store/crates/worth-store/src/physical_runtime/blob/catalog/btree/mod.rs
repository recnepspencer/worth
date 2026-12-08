mod lookup;
mod scan;
mod scrub;
pub(in crate::physical_runtime::blob::catalog) use lookup::decode_leaf_record;

pub use lookup::{PhysicalBTreeIndex, PhysicalBTreePointObservation, PhysicalBTreeReadCounters};
pub use scan::{PhysicalBTreeRangeCursor, PhysicalBTreeRangeEntry};
