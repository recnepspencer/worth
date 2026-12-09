//! Each cluster's laws, declared once: how a merge treats its rows, how an
//! entity's delete reaches them and which scope holds them. [`SystemCluster::policy`] is one exhaustive match, so a new
//! reserved cluster does not compile until its laws are declared.

use super::key::{RowKey, Scope, SystemCluster, RESERVED_CLUSTERS};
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ClusterPolicy {
    pub(crate) merge: MergeLaw,
    pub(crate) delete: DeleteLaw,
    /// The scope every row of the cluster lies in; [`RowKey::system`]
    /// takes it from here.
    pub(crate) scope: Scope,
}

const fn law(merge: MergeLaw, delete: DeleteLaw, scope: Scope) -> ClusterPolicy {
    ClusterPolicy {
        merge,
        delete,
        scope,
    }
}

use DeleteLaw::{Authored, DerivedCleanup};
use MergeLaw::{Raw, Rebuild};
use Scope::{Branch, Home};

impl ClusterPolicy {
    /// An application cluster: entity aspects, authored and merged raw.
    pub(crate) const APPLICATION: Self = law(Raw, Authored, Branch);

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
            Self::Directory | Self::Receipts | Self::Schedules => law(Raw, Authored, Branch),
            Self::RelationOut | Self::RelationIn | Self::Names => law(Raw, DerivedCleanup, Branch),
            Self::Unique | Self::NameHolders | Self::EdgeNames => {
                law(Rebuild, DerivedCleanup, Branch)
            }
            Self::HomeGrants
            | Self::BranchProtections
            | Self::Principals
            | Self::Memberships
            | Self::Records
            | Self::Effects
            | Self::Frontiers
            | Self::Tags
            | Self::Memo
            | Self::KeyedRuns
            | Self::SpentNonces => law(Raw, Authored, Home),
        }
    }
}
