//! Each cluster's laws, declared once: the `system_clusters!` table in
//! `key.rs` gives every reserved cluster one row of [`ClusterSpec`]
//! columns, and [`ClusterSpec::APPLICATION`] gives the application
//! clusters theirs. [`SystemCluster::spec`] is one exhaustive match
//! generated from that table, so a new reserved cluster does not compile
//! until every column is declared, and every reader decides by these
//! columns rather than by naming clusters.

use worth_id::EntityId;

use super::graph::RECORD_REFERENCE;
use super::key::{InertWrite, RowKey, Scope, SystemCluster, RESERVED_CLUSTERS};
use crate::Error;

/// Where a cluster's rows are stored, and what may drop them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StorageTier {
    /// The branch's own truth: forked and rewound with its branch.
    AuthoritativeBranch,
    /// The home's own truth: never forked or rewound; copied whole by an
    /// environment fork.
    AuthoritativeHome,
    /// A home-wide cache whose entries could each be dropped and
    /// recomputed. Nothing evicts it yet: its rows persist like an
    /// authoritative home row's.
    EvictableMemo,
}

impl StorageTier {
    /// The key scope every row of the tier lies in; [`RowKey::system`]
    /// takes it from here.
    pub const fn scope(self) -> Scope {
        match self {
            Self::AuthoritativeBranch => Scope::Branch,
            Self::AuthoritativeHome | Self::EvictableMemo => Scope::Home,
        }
    }
}

/// How a three-way merge treats a cluster's rows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RowMergeMode {
    /// Merged row by row against the bases.
    Raw,
    /// Never merged: rebuilt from the merged rows they index.
    Rebuild,
}

/// How an entity's delete reaches a cluster's rows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OnDelete {
    /// The entity's own rows: the delete removes them directly.
    Authored,
    /// Rows about the entity that their owner's cleanup removes or retires
    /// (edges, claims, names), never deleted as the entity's own.
    DerivedCleanup,
}

/// What referential integrity requires of a branch row a commit changes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ReferentialRule {
    /// Nothing: the row refers to no other row.
    Unchecked,
    /// A written row's entity is placed, by its directory row, in the
    /// row's cluster.
    PlacedInCluster,
    /// A directory row that goes or moves leaves no row behind; one that
    /// goes leaves no edge or live name either.
    Directory,
    /// An edge's two halves stand or fall together, on placed endpoints.
    HalfEdge,
    /// A written live lineage record names a holder that stands.
    Lineage,
    /// A written entity holder-index row that resolves to a live name sits
    /// on an entity that stands.
    EntityHolderIndex,
    /// A written edge holder-index row that resolves to a live name sits
    /// on an edge that stands.
    EdgeHolderIndex,
    /// A settled row, its list of witnesses and their reverse records stand
    /// or fall together, and one identity keeps one list.
    Witness,
}

/// The entities a row belongs to, which a merge's deletion settlement
/// visits when that row changes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RowEndpoints {
    /// No entity in the key. A lineage record carries its holder in the cell.
    NoEntity,
    /// The key's entity.
    Entity,
    /// The key's entity and its item: both endpoints of an edge, but for
    /// a record reference's.
    EntityAndItem,
}

impl RowEndpoints {
    /// The entities `key`, a row of a cluster with these endpoints,
    /// belongs to, in key order. A reference to a home record belongs to
    /// the row that holds it: the record is no entity of the branch.
    pub fn of(self, key: &RowKey) -> [Option<EntityId>; 2] {
        match self {
            Self::EntityAndItem if key.aspect().get() == RECORD_REFERENCE => {
                match key.cluster() == SystemCluster::RelationIn.id() {
                    true => [None, Some(key.item())],
                    false => [Some(key.entity()), None],
                }
            }
            Self::NoEntity => [None, None],
            Self::Entity => [Some(key.entity()), None],
            Self::EntityAndItem => [Some(key.entity()), Some(key.item())],
        }
    }
}

/// Whether a cluster's rows decide what a view may disclose, so its
/// disclosure fingerprint must name their content.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DisclosureInput {
    /// Read by authorization: principals, memberships, grants and branch
    /// protections. Only an authoritative home cluster may decide: the
    /// fingerprint names these rows by range stamps over home rows, which
    /// are never rewound.
    Decides,
    /// Read by authorization from the branch's own rows: where an entity is
    /// placed and the relation edges inheritance and conflict rules follow.
    /// A posture names them by the commit that last moved them, its
    /// relation epoch, since branch rows are rewound and forked. A settled
    /// row's witnesses decide only that row and never change, so settling
    /// or retracting one moves no epoch.
    DecidesOnBranch,
    /// Never read by an authorization decision.
    Inert,
}

/// Which durable work a cluster's rows decide, so a write of one wakes
/// only the drivers of that work.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkInput {
    /// None.
    Idle,
    /// When a schedule next fires.
    Schedules,
    /// When an effect next dispatches.
    Effects,
    SchedulesAndEffects,
    /// When a lease next expires.
    Leases,
    /// When a keyed record next expires.
    Expiries,
}

/// One cluster's laws.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct ClusterSpec {
    pub tier: StorageTier,
    pub merge: RowMergeMode,
    pub(crate) on_delete: OnDelete,
    pub(crate) referential: ReferentialRule,
    pub endpoints: RowEndpoints,
    pub disclosure: DisclosureInput,
    pub(crate) inert_write: InertWrite,
    pub work: WorkInput,
}

impl ClusterSpec {
    /// An application cluster: entity aspects, authored, merged raw and
    /// placed by their entity's directory row.
    const APPLICATION: Self = Self {
        tier: StorageTier::AuthoritativeBranch,
        merge: RowMergeMode::Raw,
        on_delete: OnDelete::Authored,
        referential: ReferentialRule::PlacedInCluster,
        endpoints: RowEndpoints::Entity,
        disclosure: DisclosureInput::Inert,
        inert_write: InertWrite::Forbidden,
        work: WorkInput::Idle,
    };

    /// The laws of `cluster`, if it is an application cluster or a
    /// declared reserved one.
    pub fn declared(cluster: u64) -> Option<Self> {
        if cluster < RESERVED_CLUSTERS {
            return Some(Self::APPLICATION);
        }
        SystemCluster::of(cluster).map(SystemCluster::spec)
    }

    /// The laws of the cluster `key` lies in.
    pub fn of(key: &RowKey) -> Result<Self, Error> {
        Self::declared(key.cluster()).ok_or(Error::Corrupt("a row in no declared cluster"))
    }
}
