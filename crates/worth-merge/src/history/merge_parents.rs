//! The two parents of a merge, and the generation of any successor.

use crate::Error;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// The owner ordinals of a merge's parents. They are never the same commit.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct MergeOrdinals {
        mainline: u64,
        source: u64,
    }

    /// What a merge is asked to join, as its owner sees it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    // v2-guard: plain-data
    pub struct MergeClaim {
        /// The commit the reference selects now.
        pub selected: u64,
        pub mainline: u64,
        pub source: u64,
        /// Both commits belong to the owner that records the merge.
        pub same_owner: bool,
        /// The owner retains the source commit.
        pub source_retained: bool,
    }

}

#[cfg(verus_keep_ghost)]
verus! {
    impl MergeOrdinals {
        pub closed spec fn spec_mainline(&self) -> u64 { self.mainline }
        pub closed spec fn spec_source(&self) -> u64 { self.source }
    }

    /// What every admitted merge satisfies.
    pub open spec fn mergeable(claim: MergeClaim) -> bool {
        claim.same_owner
        && claim.mainline == claim.selected
        && claim.source_retained
        && claim.mainline != claim.source
    }
}

dag_fn! {
    /// Admit exactly the two distinct, owned commits whose mainline the
    /// reference still selects and whose source is retained.
    pub fn admit_merge[](claim: MergeClaim)
        -> (admitted: Result<MergeOrdinals, Error>);
    ensures {
        admitted is Ok <==> mergeable(claim),
        admitted matches Ok(parents) ==> parents.spec_mainline() == claim.mainline
            && parents.spec_source() == claim.source
            && parents.spec_mainline() != parents.spec_source(),
        admitted matches Err(Error::ForeignOwner) ==> !claim.same_owner,
        admitted matches Err(Error::MainlineMoved) ==>
            claim.mainline != claim.selected,
        admitted matches Err(Error::SourceUnavailable) ==> !claim.source_retained,
        admitted matches Err(Error::SameCommit) ==> claim.mainline == claim.source,
    }
    body {
        if !claim.same_owner {
            return Err(Error::ForeignOwner);
        }
        if claim.mainline != claim.selected {
            return Err(Error::MainlineMoved);
        }
        if claim.mainline == claim.source {
            return Err(Error::SameCommit);
        }
        if !claim.source_retained {
            return Err(Error::SourceUnavailable);
        }
        Ok(MergeOrdinals { mainline: claim.mainline, source: claim.source })
    }
}

#[cfg(not(verus_keep_ghost))]
impl MergeOrdinals {
    pub const fn mainline(&self) -> u64 {
        self.mainline
    }

    pub const fn source(&self) -> u64 {
        self.source
    }
}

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
