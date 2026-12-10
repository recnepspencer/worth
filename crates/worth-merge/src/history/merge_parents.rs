//! The generation of a merge's successor.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

dag_fn! {
    /// One more than the newest parent, or nothing once generations run out.
    pub fn successor_generation[](mainline: u64, source: Option<u64>)
        -> (generation: Option<u64>);
    ensures {
        ({
            let newest = match source {
                Some(source) if source > mainline => source,
                _ => mainline,
            };
            &&& generation is None <==> newest == u64::MAX
            &&& generation matches Some(generation) ==> generation == newest + 1
                && mainline < generation
                && (source matches Some(source) ==> source < generation)
        }),
    }
    body {
        let newest = match source {
            Some(source) => if source > mainline { source } else { mainline },
            None => mainline,
        };
        if newest == u64::MAX {
            None
        } else {
            Some(newest + 1)
        }
    }
}
