#![allow(unexpected_cfgs)]

//! Exact lookup over the WAL writer's occupied inline anchor claims.
#[macro_use]
mod macros;

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    #[derive(Clone, Copy)]
    pub(super) struct AnchorClaimKey {
        pub(super) first: u128,
        pub(super) last: u128,
    }
}

verus_scan_fn! {
    pub(super) fn contains(claims: &[AnchorClaimKey], name: AnchorClaimKey) -> (found: bool);
    ensures {
        found <==> exists|i: int| 0 <= i < claims@.len()
            && #[trigger] claims@[i].first == name.first && claims@[i].last == name.last,
    }
    init {
        let mut index = 0;
    }
    while (index < claims.len())
    invariant {
        0 <= index <= claims@.len(),
        forall|i: int| 0 <= i < index ==>
            #[trigger] claims@[i].first != name.first || claims@[i].last != name.last,
    }
    decreases { claims.len() - index }
    step {
        let claim = claims[index];
        if claim.first == name.first && claim.last == name.last {
            return true;
        }
        index += 1;
    }
    after { false }
}
