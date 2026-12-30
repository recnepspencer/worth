//! Only an installed law of the right audience may resolve or release.
//! A live answer is a reset after an authority change, even at equal value.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_fn! {
    pub(crate) fn fold_installed(listed: bool, bound: bool, released: bool, requested_release: bool) -> (ok: bool);
    ensures { ok <==> listed && bound && released == requested_release, }
    body { listed && bound && released == requested_release }
}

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
