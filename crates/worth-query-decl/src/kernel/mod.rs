//! Rank visibility for producer dependencies shared by assembly and settlement.
#![allow(unexpected_cfgs)]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[macro_use]
#[path = "../../../../tools/verus/verus_macros.rs"]
mod verus_macros;

verus_fn! {
    /// A current observation needs the writer to settle even when an
    /// additional read observes only the strict prefix.
    pub(crate) fn earlier_only(field: bool, probe: bool, current: bool) -> (prefix: bool);
    ensures {
        prefix <==> !current && (field || probe),
    }
    body {
        (field || probe) && !current
    }
}
