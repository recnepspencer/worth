//! Only an installed law of the right audience may resolve or release.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_fn! {
    pub(crate) fn fold_installed(listed: bool, bound: bool, released: bool, requested_release: bool) -> (ok: bool);
    ensures { ok <==> listed && bound && released == requested_release, }
    body { listed && bound && released == requested_release }
}
