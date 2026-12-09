//! The clustered key every scope shares: `(scope, cluster, entity, aspect,
//! item)`. One entity's aspects sit side by side inside its cluster, so a
//! cluster scan, an entity read and an aspect read are each one key range.

use std::cmp::Ordering;
use std::ops::RangeInclusive;

use worth_id::{EntityId, SchemaAspectId, TableId};

/// Which lifecycle a row follows.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum Scope {
    /// Forks and rewinds with its branch.
    Branch,
    /// Never forks or rewinds; copied whole by an environment fork.
    Home,
    /// Process-local; never persisted.
    Volatile,
}

impl Scope {
    pub(crate) const fn tag(self) -> u8 {
        match self {
            Self::Branch => 0,
            Self::Home => 1,
            Self::Volatile => 2,
        }
    }
}

/// Application clusters lie below this; relational's own rows above it.
pub const RESERVED_CLUSTERS: u64 = u64::MAX - 64;

/// Declares the reserved clusters once: the enum, each one's id and the
/// list of all of them, so the list can never miss one.
macro_rules! system_clusters {
    ($($(#[$doc:meta])* $name:ident = $at:literal,)*) => {
        /// The reserved clusters, one per kind of row relational keeps itself.
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub(crate) enum SystemCluster {
            $($(#[$doc])* $name,)*
        }

        impl SystemCluster {
            /// Every reserved cluster, in id order.
            pub(crate) const ALL: &'static [SystemCluster] = &[$(Self::$name,)*];

            pub(crate) const fn id(self) -> u64 {
                RESERVED_CLUSTERS + 1 + match self {
                    $(Self::$name => $at,)*
                }
            }
        }
    };
}

system_clusters! {
    /// Branch: entity -> its cluster and disclosure scope.
    Directory = 0,
    /// Branch: `(from, relation, to)` edges.
    RelationOut = 1,
    /// Branch: the same edges keyed by their target.
    RelationIn = 2,
    /// Branch: unique-key claims.
    Unique = 3,
    /// Branch: action idempotency receipts.
    Receipts = 4,
    /// Branch: persistent naming lineage.
    Names = 5,
    /// Branch: schedule definitions.
    Schedules = 6,
    /// Home: principals and their status.
    Principals = 7,
    /// Home: group memberships and relation facts.
    Memberships = 8,
    /// Home: home-wide grants.
    HomeGrants = 9,
    /// Home: global records branches may reference.
    Records = 10,
    /// Home: the effect ledger.
    Effects = 11,
    /// Home: schedule frontiers.
    Frontiers = 12,
    /// Home: tags and durable frontier pins.
    Tags = 13,
    /// Home: the tier-two memo slice.
    Memo = 14,
    /// Home: each branch's protection, never rewound with the branch.
    BranchProtections = 15,
    /// Home: principal-bound idempotency receipts of keyed runs.
    KeyedRuns = 16,
    /// Branch: entity -> the name it holds.
    NameHolders = 17,
    /// Branch: relation edge -> the name it holds.
    EdgeNames = 18,
    /// Home: spent single-use fresh-authentication nonces.
    SpentNonces = 19,
}

impl SystemCluster {
    /// The reserved cluster `cluster` names, if any.
    pub(crate) fn of(cluster: u64) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|system| system.id() == cluster)
    }
}

pub(crate) const NO_ITEM: EntityId = EntityId::new(TableId::new(0), 0, 0);
const LAST_ENTITY: EntityId = EntityId::new(TableId::new(u32::MAX), u64::MAX, u32::MAX);
/// The aspect that records an entity's existence.
pub(crate) const PRESENCE: SchemaAspectId = SchemaAspectId::new(0);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct RowKey {
    scope: Scope,
    cluster: u64,
    entity: EntityId,
    aspect: SchemaAspectId,
    item: EntityId,
}

impl RowKey {
    pub(crate) const fn new(
        scope: Scope,
        cluster: u64,
        entity: EntityId,
        aspect: SchemaAspectId,
    ) -> Self {
        Self {
            scope,
            cluster,
            entity,
            aspect,
            item: NO_ITEM,
        }
    }

    pub(crate) const fn with_item(self, item: EntityId) -> Self {
        Self { item, ..self }
    }

    /// A row of a reserved cluster, in the scope its policy declares.
    pub(crate) const fn system(
        cluster: SystemCluster,
        entity: EntityId,
        aspect: SchemaAspectId,
    ) -> Self {
        Self::new(cluster.policy().scope, cluster.id(), entity, aspect)
    }

    pub(crate) const fn scope(&self) -> Scope {
        self.scope
    }

    pub(crate) const fn cluster(&self) -> u64 {
        self.cluster
    }

    pub(crate) const fn entity(&self) -> EntityId {
        self.entity
    }

    pub(crate) const fn aspect(&self) -> SchemaAspectId {
        self.aspect
    }

    pub(crate) const fn item(&self) -> EntityId {
        self.item
    }

    /// Every row of one cluster.
    pub(crate) fn cluster_range(scope: Scope, cluster: u64) -> RangeInclusive<RowKey> {
        let low = Self::new(scope, cluster, NO_ITEM, SchemaAspectId::new(0));
        let high = Self::new(scope, cluster, LAST_ENTITY, SchemaAspectId::new(u32::MAX))
            .with_item(LAST_ENTITY);
        low..=high
    }

    /// Every aspect and item of one entity.
    pub(crate) fn entity_range(
        scope: Scope,
        cluster: u64,
        entity: EntityId,
    ) -> RangeInclusive<RowKey> {
        let low = Self::new(scope, cluster, entity, SchemaAspectId::new(0));
        let high =
            Self::new(scope, cluster, entity, SchemaAspectId::new(u32::MAX)).with_item(LAST_ENTITY);
        low..=high
    }

    /// Every item of one entity's aspect.
    pub(crate) fn items_range(self) -> RangeInclusive<RowKey> {
        self.with_item(NO_ITEM)..=self.with_item(LAST_ENTITY)
    }

    fn ordering_tuple(&self) -> (u8, u64, EntityId, u32, EntityId) {
        (
            self.scope.tag(),
            self.cluster,
            self.entity,
            self.aspect.get(),
            self.item,
        )
    }
}

/// Ordered by scope tag, then cluster, entity, aspect and item; the derived
/// orders of `EntityId` (table, slot, generation) are unsigned throughout.
impl Ord for RowKey {
    fn cmp(&self, other: &Self) -> Ordering {
        self.ordering_tuple().cmp(&other.ordering_tuple())
    }
}

impl PartialOrd for RowKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
