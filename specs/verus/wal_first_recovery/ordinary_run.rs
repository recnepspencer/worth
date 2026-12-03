//! proof-mirror: workspaces/worth-store/crates/worth-store-recovery-physics/src/source_precedence/ordinary_root_step/run.rs:189-209 sha256:94cf7a900c10173804169e0c86664f3ea144548d7f86c980b6c941a872ecec42
use vstd::prelude::*;

verus! {

pub open spec fn ordered(keys: Seq<int>) -> bool {
    forall|i: int, j: int| 0 <= i < j < keys.len() ==> #[trigger] keys[i] <= #[trigger] keys[j]
}

pub open spec fn adjacent_distinct(keys: Seq<int>) -> bool {
    forall|i: int| 0 <= i && i + 1 < keys.len() ==> #[trigger] keys[i] != #[trigger] keys[i + 1]
}

// The sort may permute equal operations. Ordered adjacency still detects every
// duplicate, including when its two instances were far apart in WAL order.
pub proof fn sorted_adjacency_rejects_every_duplicate(keys: Seq<int>)
    requires ordered(keys), adjacent_distinct(keys)
    ensures forall|i: int, j: int| 0 <= i < j < keys.len() ==> #[trigger] keys[i] != #[trigger] keys[j]
{
    assert forall|i: int, j: int| 0 <= i < j < keys.len()
        implies #[trigger] keys[i] != #[trigger] keys[j] by {
        if i + 1 == j {
            assert(keys[i] != keys[i + 1]);
        } else {
            assert(keys[i] <= keys[i + 1]);
            assert(keys[i + 1] <= keys[j]);
            assert(keys[i] != keys[i + 1]);
        }
    }
}

} // verus!
