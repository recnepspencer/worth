//! Projections over every branch of a Home, and invariants on their outputs.
//!
//! A projection maps one changed entity at a time to at most one keyed
//! contribution, then reduces the contributions of all branches for one key.
//! An invariant judges the reduced outputs a head move would publish; the
//! runtime evaluates it for every head move, before the move takes effect.
use std::hash::Hash;
use std::marker::PhantomData;

use crate::application_schema::fragment::{Fragment, Global, RecordSelection};
use crate::application_schema::{
    ApplicationAbilityRef, ApplicationEntityMarkerIdentity, ApplicationReadableScalarValueBinding,
    ApplicationSchema,
};
pub use worth_foundational::facade::{AspectValue, EntityId};

/// The global ability a projection requires before readers may see its result.
pub struct CrossBranchProjectionAbility<Schema> {
    ability: &'static str,
    scope: &'static str,
    schema: PhantomData<fn() -> Schema>,
}

impl<Schema> CrossBranchProjectionAbility<Schema> {
    #[doc(hidden)]
    pub const fn declared<Ability, Scope>(
        reference: ApplicationAbilityRef<Schema, Ability, Scope>,
    ) -> Self
    where
        Scope: ApplicationEntityMarkerIdentity<Schema>,
    {
        Self {
            ability: reference.name(),
            scope: reference.scope(),
            schema: PhantomData,
        }
    }

    pub const fn ability(&self) -> &'static str {
        self.ability
    }

    pub const fn scope(&self) -> &'static str {
        self.scope
    }
}

/// The schema and explicit ability lowered by the projection derive.
pub trait CrossBranchProjectionDeclaration {
    type Schema: ApplicationSchema;

    const ABILITY: CrossBranchProjectionAbility<Self::Schema>;
}

/// The optional prior and successor row of the single entity being mapped.
pub struct EntityProjectionDelta<Row> {
    before: Option<Row>,
    after: Option<Row>,
}

impl<Row> EntityProjectionDelta<Row> {
    pub const fn new(before: Option<Row>, after: Option<Row>) -> Self {
        Self { before, after }
    }

    pub const fn before(&self) -> Option<&Row> {
        self.before.as_ref()
    }

    pub const fn after(&self) -> Option<&Row> {
        self.after.as_ref()
    }
}

/// An opaque label distinguishing contributing branches. It carries no branch
/// name and is stable only within one reduction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ContributingBranch(u64);

impl ContributingBranch {
    #[doc(hidden)]
    pub const fn labelled(ordinal: u64) -> Self {
        Self(ordinal)
    }
}

/// The contributions of every branch to one projection key.
pub struct BranchContributionSet<'selection, Contribution> {
    entries: &'selection [(ContributingBranch, Contribution)],
}

impl<'selection, Contribution> BranchContributionSet<'selection, Contribution> {
    pub const fn new(entries: &'selection [(ContributingBranch, Contribution)]) -> Self {
        Self { entries }
    }

    pub fn entries(&self) -> impl ExactSizeIterator<Item = (&ContributingBranch, &Contribution)> {
        self.entries.iter().map(|(branch, value)| (branch, value))
    }
}

/// Canonical bytes of a projection key, as the Home journals its reachability.
pub trait CrossBranchKey: Clone + Eq + Hash + std::fmt::Debug + Send + Sync + 'static {
    fn encode(&self, output: &mut Vec<u8>);
    fn decode(bytes: &[u8]) -> Option<Self>;
}

impl CrossBranchKey for u64 {
    fn encode(&self, output: &mut Vec<u8>) {
        output.extend_from_slice(&self.to_le_bytes());
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        Some(Self::from_le_bytes(bytes.try_into().ok()?))
    }
}

impl CrossBranchKey for String {
    fn encode(&self, output: &mut Vec<u8>) {
        output.extend_from_slice(self.as_bytes());
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        String::from_utf8(bytes.to_vec()).ok()
    }
}

impl CrossBranchKey for EntityId {
    fn encode(&self, output: &mut Vec<u8>) {
        output.extend_from_slice(&self.partition_id.as_u32().to_le_bytes());
        output.extend_from_slice(&self.local_slot.as_u64().to_le_bytes());
        output.extend_from_slice(&self.generation.as_u32().to_le_bytes());
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        let bytes: [u8; 16] = bytes.try_into().ok()?;
        let partition = u32::from_le_bytes(bytes[0..4].try_into().ok()?);
        let slot = u64::from_le_bytes(bytes[4..12].try_into().ok()?);
        let generation = u32::from_le_bytes(bytes[12..16].try_into().ok()?);
        let partition = worth_foundational::facade::PartitionId::new(partition);
        Some(Self::new(partition, slot, generation))
    }
}

/// A declared field could not be read or decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CrossBranchFieldDenial {
    Unavailable(&'static str),
    InvalidValue(&'static str),
}

/// Supplies a stored field value; implemented by the runtime.
pub trait CrossBranchFieldSource {
    fn value(
        &self,
        aspect: &str,
        field: &str,
    ) -> Result<Option<AspectValue>, CrossBranchFieldDenial>;
}

/// The declared fields of the one entity version being decoded.
pub struct CrossBranchRowFields<'source> {
    source: &'source dyn CrossBranchFieldSource,
}

impl<'source> CrossBranchRowFields<'source> {
    pub const fn new(source: &'source dyn CrossBranchFieldSource) -> Self {
        Self { source }
    }

    pub fn get<F: RecordSelection>(
        &self,
        field: F,
    ) -> Result<Option<F::Value>, CrossBranchFieldDenial> {
        decode::<F>(self.source.value(field.aspect(), field.field())?, field)
    }
}

/// A projection row decoded from the declared fields of one entity version.
pub trait CrossBranchProjectionRow: Sized + 'static {
    /// The declared entity whose versions decode into this row.
    const ENTITY: &'static str;

    fn decode(fields: &CrossBranchRowFields<'_>) -> Result<Self, CrossBranchFieldDenial>;
}

/// Supplies a field of an entity at the global revision under evaluation.
pub trait CrossBranchGlobalSource {
    /// `kind` names the declared entity; `entity` is its identity.
    fn value(
        &self,
        entity: EntityId,
        kind: &str,
        aspect: &str,
        field: &str,
    ) -> Result<Option<AspectValue>, CrossBranchFieldDenial>;

    /// The entity whose unique `field` holds `value`, if any.
    fn find(
        &self,
        kind: &str,
        aspect: &str,
        field: &str,
        value: &AspectValue,
    ) -> Result<Option<EntityId>, CrossBranchFieldDenial>;
}

/// Global records at the exact revision a head move is judged against.
pub struct CrossBranchGlobal<'source> {
    source: &'source dyn CrossBranchGlobalSource,
}

impl<'source> CrossBranchGlobal<'source> {
    pub const fn new(source: &'source dyn CrossBranchGlobalSource) -> Self {
        Self { source }
    }

    pub fn get<F>(
        &self,
        entity: EntityId,
        field: F,
    ) -> Result<Option<F::Value>, CrossBranchFieldDenial>
    where
        F: RecordSelection,
        F::Fragment: Fragment<Truth = Global>,
    {
        let value = self
            .source
            .value(entity, field.entity(), field.aspect(), field.field())?;
        decode::<F>(value, field)
    }

    /// The global entity whose unique `field` holds `value`.
    pub fn find<F>(
        &self,
        field: F,
        value: &F::Value,
    ) -> Result<Option<EntityId>, CrossBranchFieldDenial>
    where
        F: RecordSelection,
        F::Fragment: Fragment<Truth = Global>,
    {
        let encoded =
            <F::Binding as crate::application_schema::ApplicationScalarValueBinding>::encode(value)
                .map_err(|_| CrossBranchFieldDenial::InvalidValue(field.field()))?;
        self.source
            .find(field.entity(), field.aspect(), field.field(), &encoded)
    }
}

fn decode<F: RecordSelection>(
    value: Option<AspectValue>,
    field: F,
) -> Result<Option<F::Value>, CrossBranchFieldDenial> {
    value
        .map(|value| F::Binding::decode(&value))
        .transpose()
        .map_err(|_| CrossBranchFieldDenial::InvalidValue(field.field()))
}

/// Entity-local mapping and key-local reduction for a cross-branch projection.
///
/// Mapping receives only the entity and its own row delta. The reducer
/// receives every branch's contributions to one key and the global revision.
pub trait WorthCrossBranchProjectionSpec: CrossBranchProjectionDeclaration {
    type Row: CrossBranchProjectionRow;
    type Key: CrossBranchKey;
    type Contribution: Clone + PartialEq + Send + Sync + 'static;
    type Output;

    fn map_entity(
        entity: EntityId,
        delta: &EntityProjectionDelta<Self::Row>,
    ) -> Option<(Self::Key, Self::Contribution)>;

    fn reduce_key(
        key: &Self::Key,
        contributions: &BranchContributionSet<'_, Self::Contribution>,
        global: &CrossBranchGlobal<'_>,
    ) -> Self::Output;
}

/// A projection key as it would appear before and after a head move.
/// An absent output means no branch contributed to that key.
pub struct CrossBranchProjectionChange<Key, Output> {
    pub key: Key,
    pub before: Option<Output>,
    pub after: Option<Output>,
}

/// An invariant's refusal: the head does not move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrossBranchInvariantRefusal {
    pub code: &'static str,
    pub detail: String,
}

/// Judges the outputs of one head move as a whole, including every key a
/// compound move such as a merge or an undo changes.
pub trait WorthQueryCrossBranchInvariant: Send + Sync + 'static {
    type Projection: WorthCrossBranchProjectionSpec;

    fn admit(
        &self,
        changes: &[CrossBranchProjectionChange<
            <Self::Projection as WorthCrossBranchProjectionSpec>::Key,
            <Self::Projection as WorthCrossBranchProjectionSpec>::Output,
        >],
        global: &CrossBranchGlobal<'_>,
    ) -> Result<(), CrossBranchInvariantRefusal>;
}
