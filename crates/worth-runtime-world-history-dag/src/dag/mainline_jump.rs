//! The skew-binary join decision used when admitting a first-parent index row.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

dag_fn! {
    pub fn joined_jump[](
        parent: u64,
        first: u64,
        second: u64,
    ) -> (joined: bool);
    requires {
        second < first < parent,
    }
    ensures {
        joined <==> parent as int - first as int == first as int - second as int,
        joined ==> parent as int + 1 - second as int
            == 2 * (parent as int - first as int) + 1,
    }
    body {
        parent - first == first - second
    }
}
