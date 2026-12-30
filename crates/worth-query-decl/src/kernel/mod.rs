//! Rank visibility for producer dependencies shared by assembly and settlement.
#![allow(unexpected_cfgs)]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
#[macro_use]
#[path = "../../../../tools/verus/verus_macros.rs"]
mod verus_macros;

verus_fn! {
    /// Stored emissions and their fixed projections inherit the writer's
    /// rank. Computed values still depend on a complete formula group.
    pub(crate) fn ranked_supplier(emitted: bool, derived_input: bool) -> (ranked: bool);
    ensures {
        ranked <==> emitted && !derived_input,
    }
    body {
        emitted && !derived_input
    }
}

verus_fn! {
    /// A ranked writer sees its own prior emissions. Other readers must
    /// wait for current inputs, even beside an earlier observation.
    pub(crate) fn earlier_only(
        field: bool, probe: bool, output: bool, current: bool, own: bool, ranked_supplier: bool,
    ) -> (prefix: bool);
    ensures {
        prefix <==> ranked_supplier && (own || (!current && (field || probe || output))),
    }
    body {
        ranked_supplier && (own || (field || probe || output) && !current)
    }
}
