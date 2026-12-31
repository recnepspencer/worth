//! A reduction is authorized by a head. Separate views need the shared
//! access cache of one open home. An unpublished head has no such cache
//! and must be its own retained source through settled release.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_fn! {
    pub(crate) fn reduction_source(head: bool, common: bool, identical: bool, held: bool) -> (admit: bool);
    ensures {
        admit ==> head,
        admit && !common ==> identical && held,
        head && common ==> admit,
        head && identical && held ==> admit,
    }
    body {
        head && (common || (identical && held))
    }
}
