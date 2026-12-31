//! A live answer is a reset after an authority change, even at equal value.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_fn! {
    pub(crate) fn fold_save(writer: bool, attempt: bool, complete: bool) -> (save: bool);
    ensures { save <==> writer && !attempt && complete, }
    body { writer && !attempt && complete }
}

verus_fn! {
    pub(crate) fn fold_notify(reset: bool, equal: bool) -> (send: bool);
    ensures { send <==> reset || !equal, }
    body { reset || !equal }
}
