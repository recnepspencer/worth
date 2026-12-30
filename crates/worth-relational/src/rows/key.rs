//! The clustered key every scope shares: `(scope, cluster, entity, aspect,
//! item)`. One entity's aspects sit side by side inside its cluster, so a
//! cluster scan, an entity read and an aspect read are each one key range.

use std::ops::RangeInclusive;

use worth_id::{EntityId, SchemaAspectId, TableId};

use super::spec::{
    ClusterSpec, DisclosureInput, OnDelete, ReferentialRule, RowEndpoints, RowMergeMode,
    StorageTier, WorkInput,
};

/// Which lifecycle a row follows.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Scope {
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

/// The application cluster rows of disclosure scope `scope` are placed in:
/// deterministic and below [`RESERVED_CLUSTERS`], so every row a placer
/// puts by it shares one contiguous key range per partition, which
/// [`ReadView::entities`](crate::ReadView::entities) scans alone.
pub const fn cluster_of(scope: worth_id::ScopeKey) -> u64 {
    scope.get() % RESERVED_CLUSTERS
}

/// Home writes an inert branch can contribute to its own commit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum InertWrite {
    Forbidden,
    KeyedReceipt,
    BranchReferenceMarker,
    AttachedCustody,
    DurableNonceSpend,
    BirthRun,
}

/// Declares the reserved clusters once: the enum, each one's id, its laws
/// and the list of all of them, so neither the list nor any law can miss
/// one.
macro_rules! system_clusters {
    ($($(#[$doc:meta])* $name:ident = $at:literal => $tier:ident, $merge:ident,
        $delete:ident, $referential:ident, $endpoints:ident, $disclosure:ident, $inert:ident, $work:ident;)*) => {
        /// The reserved clusters, one per kind of row relational keeps itself.
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum SystemCluster {
            $($(#[$doc])* $name,)*
        }

        impl SystemCluster {
            /// Every reserved cluster, in id order.
            pub(crate) const ALL: &'static [SystemCluster] = &[$(Self::$name,)*];

            pub const fn id(self) -> u64 {
                RESERVED_CLUSTERS + 1 + match self {
                    $(Self::$name => $at,)*
                }
            }

            /// This cluster's laws: its row of the table.
            pub(crate) const fn spec(self) -> ClusterSpec {
                match self {
                    $(Self::$name => ClusterSpec {
                        tier: StorageTier::$tier,
                        merge: RowMergeMode::$merge,
                        on_delete: OnDelete::$delete,
                        referential: ReferentialRule::$referential,
                        endpoints: RowEndpoints::$endpoints,
                        disclosure: DisclosureInput::$disclosure,
                        inert_write: InertWrite::$inert,
                        work: WorkInput::$work,
                    },)*
                }
            }
        }
    };
}

// Columns: id => storage tier, merge policy, on delete, referential rule,
// row endpoints, disclosure input, inert Home write, durable work it decides.
system_clusters! {
    /// Entity -> its cluster and disclosure scope.
    Directory = 0 =>
        AuthoritativeBranch, Raw, Authored, Directory, Entity, DecidesOnBranch, Forbidden, Idle;
    /// `(from, relation, to)` edges.
    RelationOut = 1 =>
        AuthoritativeBranch, Raw, DerivedCleanup, HalfEdge, EntityAndItem, DecidesOnBranch, Forbidden, Idle;
    /// The same edges keyed by their target.
    RelationIn = 2 =>
        AuthoritativeBranch, Raw, DerivedCleanup, HalfEdge, EntityAndItem, DecidesOnBranch, Forbidden, Idle;
    /// Unique-key claims.
    Unique = 3 =>
        AuthoritativeBranch, Rebuild, DerivedCleanup, Unchecked, NoEntity, Inert, Forbidden, Idle;
    /// Writer subject + output + child id -> exact local key, and
    /// (child, presence) -> subject and optional inherited position.
    Emissions = 4 =>
        AuthoritativeBranch, Rebuild, DerivedCleanup, Unchecked, NoEntity, Inert, Forbidden, Idle;
    /// Persistent naming lineage.
    Names = 5 =>
        AuthoritativeBranch, Raw, DerivedCleanup, Lineage, NoEntity, Inert, Forbidden, Idle;
    /// Schedule definitions.
    Schedules = 6 =>
        AuthoritativeBranch, Raw, Authored, Unchecked, NoEntity, Inert, Forbidden, Schedules;
    /// Principals and their status.
    Principals = 7 =>
        AuthoritativeHome, Raw, Authored, Unchecked, NoEntity, Decides, Forbidden, Idle;
    /// Group memberships and relation facts.
    Memberships = 8 =>
        AuthoritativeHome, Raw, Authored, Unchecked, NoEntity, Decides, Forbidden, Idle;
    /// Home-wide grants.
    HomeGrants = 9 =>
        AuthoritativeHome, Raw, Authored, Unchecked, NoEntity, Decides, Forbidden, Idle;
    /// Global records branches may reference.
    Records = 10 =>
        AuthoritativeHome, Raw, Authored, Unchecked, NoEntity, Inert, BranchReferenceMarker, Idle;
    /// The effect ledger.
    Effects = 11 =>
        AuthoritativeHome, Raw, Authored, Unchecked, NoEntity, Inert, Forbidden, Effects;
    /// Schedule frontiers.
    Frontiers = 12 =>
        AuthoritativeHome, Raw, Authored, Unchecked, NoEntity, Inert, Forbidden, Schedules;
    /// Tags and durable frontier pins.
    Tags = 13 =>
        AuthoritativeHome, Raw, Authored, Unchecked, NoEntity, Inert, Forbidden, Idle;
    /// The tier-two memo slice.
    Memo = 14 =>
        EvictableMemo, Raw, Authored, Unchecked, NoEntity, Inert, Forbidden, Idle;
    /// Each branch's protection, never rewound with the branch.
    BranchProtections = 15 =>
        AuthoritativeHome, Raw, Authored, Unchecked, NoEntity, Decides, Forbidden, Idle;
    /// Principal-bound idempotency receipts of keyed runs.
    KeyedRuns = 16 =>
        AuthoritativeHome, Raw, Authored, Unchecked, NoEntity, Inert, KeyedReceipt, Idle;
    /// Entity -> the name it holds.
    NameHolders = 17 =>
        AuthoritativeBranch, Rebuild, DerivedCleanup, EntityHolderIndex, Entity, Inert, Forbidden, Idle;
    /// Relation edge -> the name it holds.
    EdgeNames = 18 =>
        AuthoritativeBranch, Rebuild, DerivedCleanup, EdgeHolderIndex, EntityAndItem, Inert, Forbidden, Idle;
    /// Spent single-use authentication nonces and action plan digests.
    SpentNonces = 19 =>
        AuthoritativeHome, Raw, Authored, Unchecked, NoEntity, Inert, DurableNonceSpend, Idle;
    /// The home's effect posture: which effects it may dispatch.
    EffectPosture = 20 =>
        AuthoritativeHome, Raw, Authored, Unchecked, NoEntity, Inert, Forbidden, SchedulesAndEffects;
    /// Recorded merge and action approvals, never rewound with a branch.
    Approvals = 21 =>
        AuthoritativeHome, Raw, Authored, Unchecked, NoEntity, Inert, Forbidden, Idle;
    /// Expiring, principal-owned uploads in deadline order.
    BlobCustody = 22 =>
        AuthoritativeHome, Raw, Authored, Unchecked, NoEntity, Inert, AttachedCustody, Idle;
    /// One durable generation high-water per lease subject.
    Leases = 23 =>
        AuthoritativeHome, Raw, Authored, Unchecked, NoEntity, Inert, Forbidden, Leases;
    /// Unreleased leases ordered by deadline and subject.
    LeaseExpiries = 24 =>
        AuthoritativeHome, Raw, Authored, Unchecked, NoEntity, Inert, Forbidden, Leases;
    EffectPolicy = 25 =>
        AuthoritativeHome, Raw, Authored, Unchecked, NoEntity, Inert, Forbidden, Effects;
    EffectDue = 26 =>
        AuthoritativeHome, Raw, Authored, Unchecked, NoEntity, Inert, Forbidden, Effects;
    EffectDead = 27 =>
        AuthoritativeHome, Raw, Authored, Unchecked, NoEntity, Inert, Forbidden, Effects;
    EffectTurn = 28 =>
        AuthoritativeHome, Raw, Authored, Unchecked, NoEntity, Inert, Forbidden, Effects;
    EffectFlight = 29 =>
        AuthoritativeHome, Raw, Authored, Unchecked, NoEntity, Inert, Forbidden, Effects;
    /// The one ledger owner of a provider operation, including its retries.
    EffectOperation = 30 =>
        AuthoritativeHome, Raw, Authored, Unchecked, NoEntity, Inert, Forbidden, Effects;
    /// Deferred duplicates by stable operation anchor, then ledger id.
    EffectWait = 31 =>
        AuthoritativeHome, Raw, Authored, Unchecked, NoEntity, Inert, Forbidden, Effects;
    /// Disclosure partitions declared by governance, retained after revocation.
    DisclosureScopes = 32 =>
        AuthoritativeHome, Raw, Authored, Unchecked, NoEntity, Decides, Forbidden, Idle;
    /// Symmetric author links, never grant-bearing memberships.
    AuthorLinks = 33 =>
        AuthoritativeHome, Raw, Authored, Unchecked, NoEntity, Inert, Forbidden, Idle;
    /// The target branch's required approval groups.
    ApprovalGroups = 34 =>
        AuthoritativeHome, Raw, Authored, Unchecked, NoEntity, Inert, Forbidden, Idle;
    /// Disclosure-scoped lineage gates: `(scope, name)` while the name is
    /// disclosed in that scope, each name's scope and liveness, and the
    /// names each child-table entity discloses.
    NameScopes = 35 =>
        AuthoritativeBranch, Rebuild, DerivedCleanup, Unchecked, NoEntity, Inert, Forbidden, Idle;
    /// Settled row -> the authored rows it was computed from, and
    /// `(witness, settled row)` for each of them. Schema::merges_raw
    /// carries authored lists and back references through reconciliation.
    Witnesses = 36 =>
        AuthoritativeBranch, Rebuild, DerivedCleanup, Witness, NoEntity, DecidesOnBranch, Forbidden, Idle;
    /// Expiring keyed records ordered by `(expiry_ts, record_key)`.
    RecordExpiries = 37 =>
        AuthoritativeHome, Raw, Authored, Unchecked, NoEntity, Inert, Forbidden, Expiries;
    /// Reverse index of entity references held in partition-isolated aspects:
    /// `(target, aspect, source)` -> empty cell.
    IsolatedRefs = 38 =>
        AuthoritativeBranch, Rebuild, DerivedCleanup, Unchecked, NoEntity, Inert, Forbidden, Idle;
    /// Marker rows for non-class entities placed outside `cluster_of(scope)`:
    /// `(entity, PRESENCE)` -> empty cell.
    Noncanonical = 39 =>
        AuthoritativeBranch, Rebuild, DerivedCleanup, Unchecked, NoEntity, Inert, Forbidden, Idle;
    /// Branch and audience bound input/output coordinates to durable memo slots.
    MemoPostings = 40 =>
        EvictableMemo, Raw, Authored, Unchecked, NoEntity, Inert, Forbidden, Idle;
    /// Last validated topological rule fingerprint per owner and ranked table.
    RankValidity = 41 =>
        AuthoritativeBranch, Rebuild, DerivedCleanup, Unchecked, NoEntity, Inert, Forbidden, Idle;
    /// Occupied addresses, reverse membership and member-id postings.
    Groups = 42 =>
        AuthoritativeBranch, Rebuild, DerivedCleanup, Unchecked, NoEntity, Inert, Forbidden, Idle;
    /// Birth high water per named line, principal, scope, table and owner.
    Births = 43 =>
        AuthoritativeHome, Raw, Authored, Unchecked, NoEntity, Inert, BirthRun, Idle;
}

impl SystemCluster {
    /// The reserved cluster `cluster` names, if any.
    pub fn of(cluster: u64) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|system| system.id() == cluster)
    }
}

pub const NO_ITEM: EntityId = EntityId::new(TableId::new(0), 0, 0);
const LAST_ENTITY: EntityId = EntityId::new(TableId::new(u32::MAX), u64::MAX, u32::MAX);

/// The two entities a 32-byte digest splits into, so a row keyed by them
/// is keyed by every bit of it: each half as [`EntityId::from_le_bytes`]
/// reads it.
pub fn key_entities(key: [u8; 32]) -> (EntityId, EntityId) {
    let mut halves = [[0; EntityId::WIRE_BYTES]; 2];
    for (to, from) in halves.iter_mut().flatten().zip(key) {
        *to = from;
    }
    let [high, low] = halves;
    (EntityId::from_le_bytes(high), EntityId::from_le_bytes(low))
}
/// The aspect that records an entity's existence.
pub const PRESENCE: SchemaAspectId = SchemaAspectId::new(0);

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
// Field order is the persisted key order. Scope variants follow their tags.
pub struct RowKey {
    scope: Scope,
    cluster: u64,
    entity: EntityId,
    aspect: SchemaAspectId,
    item: EntityId,
}

impl RowKey {
    pub(crate) const MIN: Self = Self::new(Scope::Branch, 0, NO_ITEM, SchemaAspectId::new(0));
    pub(crate) const MAX: Self = Self::new(
        Scope::Volatile,
        u64::MAX,
        LAST_ENTITY,
        SchemaAspectId::new(u32::MAX),
    )
    .with_item(LAST_ENTITY);

    pub const fn new(scope: Scope, cluster: u64, entity: EntityId, aspect: SchemaAspectId) -> Self {
        Self {
            scope,
            cluster,
            entity,
            aspect,
            item: NO_ITEM,
        }
    }

    pub const fn with_item(self, item: EntityId) -> Self {
        Self { item, ..self }
    }

    /// A row of a reserved cluster, in the scope its storage tier declares.
    pub const fn system(cluster: SystemCluster, entity: EntityId, aspect: SchemaAspectId) -> Self {
        Self::new(cluster.spec().tier.scope(), cluster.id(), entity, aspect)
    }

    pub const fn scope(&self) -> Scope {
        self.scope
    }

    pub const fn cluster(&self) -> u64 {
        self.cluster
    }

    pub const fn entity(&self) -> EntityId {
        self.entity
    }

    pub const fn aspect(&self) -> SchemaAspectId {
        self.aspect
    }

    pub const fn item(&self) -> EntityId {
        self.item
    }

    /// Whether this row lives in its entity's [`EntityBundle`](super::bundle::EntityBundle):
    /// an application aspect of a branch entity. Application aspects never
    /// use `item`.
    pub const fn bundled(&self) -> bool {
        matches!(self.scope, Scope::Branch) && self.cluster < RESERVED_CLUSTERS
    }

    /// The key of the tree entry holding this row: its entity's presence
    /// key when bundled, else itself.
    pub const fn physical(&self) -> RowKey {
        match self.bundled() {
            true => Self::new(self.scope, self.cluster, self.entity, PRESENCE),
            false => *self,
        }
    }

    /// Every row of one cluster.
    pub fn cluster_range(scope: Scope, cluster: u64) -> RangeInclusive<RowKey> {
        let low = Self::new(scope, cluster, NO_ITEM, SchemaAspectId::new(0));
        let high = Self::new(scope, cluster, LAST_ENTITY, SchemaAspectId::new(u32::MAX))
            .with_item(LAST_ENTITY);
        low..=high
    }

    /// Every row in one cluster of the entities of tables `first` through
    /// `last`: entities order by table first, so they sit side by side.
    pub(crate) fn tables_range(
        scope: Scope,
        cluster: u64,
        [first, last]: [TableId; 2],
    ) -> RangeInclusive<RowKey> {
        let low = Self::new(
            scope,
            cluster,
            EntityId::new(first, 0, 0),
            SchemaAspectId::new(0),
        );
        let last = EntityId::new(last, u64::MAX, u32::MAX);
        let high =
            Self::new(scope, cluster, last, SchemaAspectId::new(u32::MAX)).with_item(LAST_ENTITY);
        low..=high
    }

    /// Every aspect and item of one entity.
    pub fn entity_range(scope: Scope, cluster: u64, entity: EntityId) -> RangeInclusive<RowKey> {
        let low = Self::new(scope, cluster, entity, SchemaAspectId::new(0));
        let high =
            Self::new(scope, cluster, entity, SchemaAspectId::new(u32::MAX)).with_item(LAST_ENTITY);
        low..=high
    }

    /// Every item of one entity's aspect.
    pub(crate) fn items_range(self) -> RangeInclusive<RowKey> {
        self.with_item(NO_ITEM)..=self.with_item(LAST_ENTITY)
    }
}
