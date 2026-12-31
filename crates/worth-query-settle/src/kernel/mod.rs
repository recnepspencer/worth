//! Admission and refusal decisions shared by Cargo and Verus.
#![allow(unexpected_cfgs)]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[macro_use]
#[path = "../../../../tools/verus/verus_macros.rs"]
mod verus_macros;

mod fold;
mod frozen;
pub(crate) use fold::fold_installed;
pub(crate) use frozen::member_guard;

verus_fn! {
    /// A graph read needs the exact operation in this reader's catalog
    /// and a type matching the registered declaration.
    pub(crate) fn graph_admitted(declared: bool, matches_type: bool) -> (allowed: bool);
    ensures {
        allowed <==> declared && matches_type,
    }
    body {
        declared && matches_type
    }
}

verus_fn! {
    /// A failed observation poisons this evaluation, including all scoped
    /// reborrows. A later success cannot repair a denied observation.
    pub(crate) fn read_refused(latched: bool, declared: bool, disclosed: bool, earlier: bool, strict: bool) -> (refused: bool);
    ensures {
        latched ==> refused,
        !refused <==> !latched && declared && disclosed && (!earlier || strict),
    }
    body {
        latched || !declared || !disclosed || (earlier && !strict)
    }
}

verus_fn! {
    /// Even a malformed manifest cannot authorize presence across witnesses.
    pub(crate) fn operation_admitted(listed: bool, witness: bool, presence: bool) -> (allowed: bool);
    ensures {
        witness && presence ==> !allowed,
        allowed <==> listed && (!witness || !presence),
    }
    body {
        listed && !(witness && presence)
    }
}
