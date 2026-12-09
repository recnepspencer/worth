//! Each cluster's laws, declared once: how a merge treats its rows, how an
//! entity's delete reaches them, what a fork does with them and which scope
//! holds them. [`SystemCluster::policy`] is one exhaustive match, so a new
//! reserved cluster does not compile until its laws are declared.

use super::key::{RowKey, SystemCluster, RESERVED_CLUSTERS};
use crate::Error;

/// How a three-way merge treats a cluster's rows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MergeLaw {
    /// Merged row by row against the bases.
    Raw,
    /// Never merged: rebuilt from the merged rows they index.
    Rebuild,
}

/// How an entity's delete reaches a cluster's rows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DeleteLaw {
    /// The entity's own rows: the delete removes them directly.
    Authored,
    /// Rows about the entity that their owner's cleanup removes or retires
    /// (edges, claims, names), never deleted as the entity's own.
    DerivedCleanup,
}

/// What a fork does with a cluster's rows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ForkLaw {
    /// Shared with the source as they stand.
    Share,
    /// The source branch's security plane, copied to the fork in its delta.
    CopyPlane,
}

/// Which scope holds a cluster's rows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ScopeLaw {
    Home,
    Branch,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ClusterPolicy {
    pub(crate) merge: MergeLaw,
    pub(crate) delete: DeleteLaw,
    pub(crate) fork: ForkLaw,
    pub(crate) scope: ScopeLaw,
}

const fn law(merge: MergeLaw, delete: DeleteLaw, fork: ForkLaw, scope: ScopeLaw) -> ClusterPolicy {
    ClusterPolicy {
        merge,
        delete,
        fork,
        scope,
    }
}

use DeleteLaw::{Authored, DerivedCleanup};
use ForkLaw::{CopyPlane, Share};
use MergeLaw::{Raw, Rebuild};
use ScopeLaw::{Branch, Home};

impl ClusterPolicy {
    /// An application cluster: entity aspects, authored and merged raw.
    pub(crate) const APPLICATION: Self = law(Raw, Authored, Share, Branch);

    /// The laws of the cluster `key` lies in.
    pub(crate) fn of(key: &RowKey) -> Result<Self, Error> {
        if key.cluster() < RESERVED_CLUSTERS {
            return Ok(Self::APPLICATION);
        }
        SystemCluster::of(key.cluster())
            .map(SystemCluster::policy)
            .ok_or(Error::Corrupt("a row in no declared cluster"))
    }
}

impl SystemCluster {
    pub(crate) const fn policy(self) -> ClusterPolicy {
        match self {
            Self::Directory | Self::Receipts | Self::Schedules => law(Raw, Authored, Share, Branch),
            Self::RelationOut | Self::RelationIn | Self::Names => {
                law(Raw, DerivedCleanup, Share, Branch)
            }
            Self::Unique | Self::NameHolders | Self::EdgeNames => {
                law(Rebuild, DerivedCleanup, Share, Branch)
            }
            Self::HomeGrants | Self::BranchProtections => law(Raw, Authored, CopyPlane, Home),
            Self::Principals
            | Self::Memberships
            | Self::Records
            | Self::Effects
            | Self::Frontiers
            | Self::Tags
            | Self::Memo
            | Self::KeyedRuns
            | Self::SpentNonces => law(Raw, Authored, Share, Home),
        }
    }
}
