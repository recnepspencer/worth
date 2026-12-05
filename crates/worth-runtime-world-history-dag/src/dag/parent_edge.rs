//! Which parent a commit's change is taken against.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// The parent a commit's change is taken against.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub enum CommitParentEdge {
        /// `parent[0]`. A merge's change against it is what the merge brought in.
        Mainline,
        /// `parent[1]`. Only a merge has it.
        MergedSource,
    }

    /// Why a commit's change has no one parent to be taken against.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum ParentSelectionDenial {
        /// The commit has no parent.
        RootCommit,
        /// The commit has two parents and the caller named neither.
        ParentNotNamed,
        NoSuchParent { index: u8 },
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    impl CommitParentEdge {
        pub open spec fn spec_index(self) -> u8 {
            match self {
                CommitParentEdge::Mainline => 0,
                CommitParentEdge::MergedSource => 1,
            }
        }
    }
}

dag_fn! {
    /// The parent `named` selects among a commit's parents. A merge's two
    /// patches differ, so a merge has to be told which, and no index past a
    /// commit's parents selects one.
    pub fn select_parent[](parents: usize, named: Option<u8>)
        -> (selected: Result<CommitParentEdge, ParentSelectionDenial>);
    requires { parents <= 2, }
    ensures {
        selected matches Ok(edge) ==> edge.spec_index() < parents
            && (named matches Some(index) ==> edge.spec_index() == index)
            && (named is None ==> parents == 1),
        selected matches Err(ParentSelectionDenial::RootCommit) ==> parents == 0,
        selected matches Err(ParentSelectionDenial::ParentNotNamed) ==>
            named is None && parents == 2,
        selected matches Err(ParentSelectionDenial::NoSuchParent { index }) ==>
            named == Some(index) && index >= parents && parents > 0,
        (parents == 1 && named is None) ==> selected is Ok,
        (named matches Some(index) && index < parents) ==> selected is Ok,
    }
    body {
        if parents == 0 {
            return Err(ParentSelectionDenial::RootCommit);
        }
        match named {
            None => if parents == 1 {
                Ok(CommitParentEdge::Mainline)
            } else {
                Err(ParentSelectionDenial::ParentNotNamed)
            },
            Some(0) => Ok(CommitParentEdge::Mainline),
            Some(1) => if parents == 2 {
                Ok(CommitParentEdge::MergedSource)
            } else {
                Err(ParentSelectionDenial::NoSuchParent { index: 1 })
            },
            Some(index) => Err(ParentSelectionDenial::NoSuchParent { index }),
        }
    }
}

impl CommitParentEdge {
    pub const fn index(self) -> u8 {
        match self {
            Self::Mainline => 0,
            Self::MergedSource => 1,
        }
    }

    pub const fn from_index(index: u8) -> Option<Self> {
        match index {
            0 => Some(Self::Mainline),
            1 => Some(Self::MergedSource),
            _ => None,
        }
    }
}
