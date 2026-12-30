//! Recovery may append a keyed writer only when its entire ownership
//! domain is fresh. Declarations::require checks the retained plan separately.
#![allow(unexpected_cfgs)]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[macro_use]
#[path = "../../../../tools/verus/verus_macros.rs"]
mod verus_macros;

verus_fn! {
    pub(crate) fn admit_writer(keyed: bool, retained_subject: bool,
        retained_emission: bool, retained_link: bool) -> (allowed: bool);
    ensures {
        allowed ==> keyed && !retained_subject && !retained_emission && !retained_link,
        keyed && !(retained_subject || retained_emission || retained_link) ==> allowed,
    }
    body {
        keyed && !retained_subject && !retained_emission && !retained_link
    }
}
