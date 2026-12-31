//! Linearization points under the home schedule mutex. The slot holds one
//! weak identity. A live identity excludes every second claimant, and only
//! its matching owner can clear it. Empty handler sets never own the slot.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_fn! {
    pub fn admit_schedule_claim(occupied: bool, overlaps_home: bool) -> (take: bool);
    ensures {
        take <==> !occupied && !overlaps_home,
        occupied ==> !take,
    }
    body {
        !(occupied || overlaps_home)
    }
}

verus_fn! {
    pub fn release_schedule_claim(registered: bool, same_owner: bool) -> (clear: bool);
    ensures {
        clear <==> registered && same_owner,
        !same_owner ==> !clear,
    }
    body {
        registered && same_owner
    }
}
