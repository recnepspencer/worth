//! Rank visibility for producer dependencies shared by assembly and settlement.
#![allow(unexpected_cfgs)]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[macro_use]
#[path = "../../../../tools/verus/verus_macros.rs"]
mod verus_macros;

verus_fn! {
    /// Only emitted rows depend on their writer's earlier ranks. An
    /// authored projection must settle before a reader filters its hits.
    pub(crate) fn earlier_only(
        field: bool, probe: bool, output: bool, current: bool, emitted: bool,
    ) -> (prefix: bool);
    ensures {
        prefix <==> emitted && !current && (field || probe || output),
    }
    body {
        emitted && (field || probe || output) && !current
    }
}
