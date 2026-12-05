//! The two parents of a merge, and the generation of any successor.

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

    /// Why two commits are not the parents of a merge.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum MergeParentsDenial {
        ForeignOwner,
        /// The mainline is not the commit the reference selects.
        MainlineMoved,
        /// The source is not a retained commit of this history.
        SourceUnavailable,
        /// A commit cannot be merged into itself.
        SameCommit,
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
        -> (admitted: Result<MergeOrdinals, MergeParentsDenial>);
    ensures {
        admitted is Ok <==> mergeable(claim),
        admitted matches Ok(parents) ==> parents.spec_mainline() == claim.mainline
            && parents.spec_source() == claim.source
            && parents.spec_mainline() != parents.spec_source(),
        admitted matches Err(MergeParentsDenial::ForeignOwner) ==> !claim.same_owner,
        admitted matches Err(MergeParentsDenial::MainlineMoved) ==>
            claim.mainline != claim.selected,
        admitted matches Err(MergeParentsDenial::SourceUnavailable) ==> !claim.source_retained,
        admitted matches Err(MergeParentsDenial::SameCommit) ==> claim.mainline == claim.source,
    }
    body {
        if !claim.same_owner {
            return Err(MergeParentsDenial::ForeignOwner);
        }
        if claim.mainline != claim.selected {
            return Err(MergeParentsDenial::MainlineMoved);
        }
        if claim.mainline == claim.source {
            return Err(MergeParentsDenial::SameCommit);
        }
        if !claim.source_retained {
            return Err(MergeParentsDenial::SourceUnavailable);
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

#[cfg(not(verus_keep_ghost))]
impl std::fmt::Display for MergeParentsDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::ForeignOwner => "The merged commit belongs to another World.",
            Self::MainlineMoved => "The branch no longer selects the merge's first parent.",
            Self::SourceUnavailable => "The merged commit is not retained.",
            Self::SameCommit => "A commit cannot be merged into itself.",
        })
    }
}

#[cfg(not(verus_keep_ghost))]
impl std::error::Error for MergeParentsDenial {}
