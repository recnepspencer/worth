//! Typed persistent names and the allocation-independent grammar that mints
//! them. A name is the domain-separated SHA-256 digest of its kind, scheme, authored
//! occurrence key, role path, sorted parent names and canonical
//! discriminator: never a slot, generation, entity id, commit or worker
//! order, and never geometry. A child digests its parents' 32 bytes, so a
//! name stays 32 bytes at any split depth.

use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

use worth_id::{derive, usize_to_u64, Derivation, Domain, EntityId};
use worth_schema::SplitKey;
use worth_value::PersistentNameId;

mod sealed {
    /// Closes [`NameKind`](super::NameKind) to this crate's kinds.
    // v2-guard: law-trait
    pub trait Sealed {}
}

/// What a holder of a name is: an entity, a relation edge, or a group.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum NameHolder {
    Entity(EntityId),
    Relation(RelationEdge),
    /// A group holds its name through its members, not through one row.
    Group,
}

impl NameHolder {
    /// The entities the holder stands on: none for a group.
    pub(crate) fn entities(self) -> Vec<EntityId> {
        match self {
            Self::Entity(entity) => vec![entity],
            Self::Relation(edge) => vec![edge.from(), edge.to()],
            Self::Group => Vec::new(),
        }
    }
}

/// One relation edge `from -[relation]-> to`, the holder of a relation name.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct RelationEdge {
    relation: u32,
    from: EntityId,
    to: EntityId,
}

impl RelationEdge {
    pub const fn new(relation: u32, from: EntityId, to: EntityId) -> Self {
        Self { relation, from, to }
    }

    pub const fn relation(self) -> u32 {
        self.relation
    }

    pub const fn from(self) -> EntityId {
        self.from
    }

    pub const fn to(self) -> EntityId {
        self.to
    }
}

/// The kind of thing a [`PersistentName`] names. Sealed: entities,
/// relations and groups are the only kinds.
// v2-guard: law-trait
pub trait NameKind: sealed::Sealed + 'static {
    /// What a name of this kind resolves to.
    type Target: Copy + Ord + fmt::Debug;
    #[doc(hidden)]
    const TAG: u8;
    #[doc(hidden)]
    fn holder(target: Self::Target) -> NameHolder;
    #[doc(hidden)]
    fn target(name: PersistentNameId, holder: NameHolder) -> Option<Self::Target>;
}

/// Names of entities.
#[derive(Debug)]
pub enum OfEntity {}
/// Names of relation edges.
#[derive(Debug)]
pub enum OfRelation {}
/// Names of groups (orbits, components) of entities.
#[derive(Debug)]
pub enum OfGroup {}

impl sealed::Sealed for OfEntity {}
impl sealed::Sealed for OfRelation {}
impl sealed::Sealed for OfGroup {}

impl NameKind for OfEntity {
    type Target = EntityId;
    const TAG: u8 = 0;
    fn holder(target: EntityId) -> NameHolder {
        NameHolder::Entity(target)
    }
    fn target(_: PersistentNameId, holder: NameHolder) -> Option<EntityId> {
        match holder {
            NameHolder::Entity(entity) => Some(entity),
            NameHolder::Relation(_) | NameHolder::Group => None,
        }
    }
}

impl NameKind for OfRelation {
    type Target = RelationEdge;
    const TAG: u8 = 1;
    fn holder(target: RelationEdge) -> NameHolder {
        NameHolder::Relation(target)
    }
    fn target(_: PersistentNameId, holder: NameHolder) -> Option<RelationEdge> {
        match holder {
            NameHolder::Relation(edge) => Some(edge),
            NameHolder::Entity(_) | NameHolder::Group => None,
        }
    }
}

impl NameKind for OfGroup {
    type Target = GroupName;
    const TAG: u8 = 2;
    fn holder(_: GroupName) -> NameHolder {
        NameHolder::Group
    }
    fn target(name: PersistentNameId, holder: NameHolder) -> Option<GroupName> {
        (holder == NameHolder::Group).then_some(PersistentName::minted(name))
    }
}

/// A persistent name of kind `K`. It has no public constructor: it is
/// minted by a transaction's naming operations, or verified against the
/// birth event a branch persisted
/// ([`ReadView::verify_name`](crate::ReadView::verify_name)), so raw bytes
/// can never pose as a name.
pub struct PersistentName<K> {
    id: PersistentNameId,
    kind: PhantomData<fn() -> K>,
}

pub type EntityName = PersistentName<OfEntity>;
pub type RelationName = PersistentName<OfRelation>;
pub type GroupName = PersistentName<OfGroup>;

impl<K> PersistentName<K> {
    pub(crate) const fn minted(id: PersistentNameId) -> Self {
        Self {
            id,
            kind: PhantomData,
        }
    }

    /// The 32 bytes of the name.
    pub fn id(self) -> PersistentNameId {
        self.id
    }
}

impl<K> Clone for PersistentName<K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K> Copy for PersistentName<K> {}

impl<K> PartialEq for PersistentName<K> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl<K> Eq for PersistentName<K> {}

impl<K> PartialOrd for PersistentName<K> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<K> Ord for PersistentName<K> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.id.cmp(&other.id)
    }
}

impl<K> Hash for PersistentName<K> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl<K> fmt::Debug for PersistentName<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PersistentName({:?})", self.id)
    }
}

/// The authored inputs of a birth: the scheme, the mandatory occurrence
/// key, the role path and the discriminator separating siblings.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NameSpec {
    pub(crate) scheme: u32,
    pub(crate) occurrence: [u8; 32],
    pub(crate) authored: bool,
    pub(crate) roles: Vec<u32>,
    pub(crate) discriminator: u64,
}

impl NameSpec {
    /// A birth in `scheme` at the authored `occurrence` key, such as the
    /// stable key of the feature or step that makes it. An empty key is
    /// refused when the name is minted.
    pub fn new(scheme: u32, occurrence: &[u8]) -> Self {
        let mut spec = Self::from_digest(scheme, derive(Domain::Occurrence, &[occurrence]));
        spec.authored = !occurrence.is_empty();
        spec
    }

    pub(crate) fn from_digest(scheme: u32, occurrence: [u8; 32]) -> Self {
        Self {
            scheme,
            occurrence,
            authored: true,
            roles: Vec::new(),
            discriminator: 0,
        }
    }

    /// Appends `role` to the role path.
    #[must_use]
    pub fn role(mut self, role: u32) -> Self {
        self.roles.push(role);
        self
    }

    /// Separates siblings that share every other input.
    #[must_use]
    pub fn discriminator(mut self, discriminator: u64) -> Self {
        self.discriminator = discriminator;
        self
    }
}

/// The finite alphabet and typed columns occupy disjoint grammar arms.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Discriminator {
    Finite(u64),
    Typed(SplitKey),
}

/// Every input a name is minted from; `parents` sorted and distinct.
pub(crate) struct Grammar<'a> {
    pub(crate) kind: u8,
    pub(crate) scheme: u32,
    pub(crate) occurrence: &'a [u8; 32],
    pub(crate) roles: &'a [u32],
    pub(crate) parents: &'a [PersistentNameId],
    pub(crate) discriminator: Discriminator,
}

impl Grammar<'_> {
    pub(crate) fn mint(&self) -> PersistentNameId {
        let hash = Derivation::new(Domain::PersistentName)
            .fixed(&[self.kind])
            .fixed(&self.scheme.to_le_bytes())
            .fixed(self.occurrence)
            .u64(usize_to_u64(self.roles.len()));
        let hash = (self.roles.iter()).fold(hash, |hash, role| hash.fixed(&role.to_le_bytes()));
        let hash = (self.parents.iter().map(|parent| parent.to_bytes())).fold(
            hash.u64(usize_to_u64(self.parents.len())),
            |hash, parent| hash.fixed(&parent),
        );
        let hash = match &self.discriminator {
            Discriminator::Finite(word) => hash.u64(*word),
            Discriminator::Typed(side) => hash
                .fixed(&[1])
                .framed(side.context.as_bytes())
                .framed(side.column.as_bytes()),
        };
        PersistentNameId::from_bytes(hash.finish())
    }
}
