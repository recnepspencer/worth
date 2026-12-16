// Nor does an embedder holding a reference make a stored field of it: the
// door that does is the row's own.
use worth_relational::{SpillRef, StoredValue};

fn smuggle(spill: SpillRef) -> StoredValue {
    worth_relational::rows::StoredValue::cold(spill)
}

fn main() {}
