//! Aspect declarations: the field shape a row of the aspect holds, its
//! disclosure policies, how a three-way merge reconciles it and whether
//! the entity references it holds must stay in their row's partition.
//!
//! A declared field of an application entity is one aspect of one field;
//! a multi-field aspect (a record, a derived index input, a key digest)
//! merges as one value.

use worth_authz::{FieldPolicy, RowShape};
use worth_id::{SchemaAspectId, TableId};
use worth_merge::MergePolicy;
use worth_value::Value;

use super::manual::ManualField;

/// How concurrent edits to one aspect of one entity merge: the laws of
/// worth-merge's Verus-proved `reconcile_field` an aspect may declare.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AspectMerge {
    /// Equal edits agree, a one-sided edit wins, two different edits
    /// conflict, over the aspect's whole cell.
    ThreeWay,
    /// A one-field `Int` counter: both sides' deltas add, within the range.
    Counter { minimum: i64, maximum: i64 },
    /// Two different edits keep the later logical write: the higher stamp,
    /// then the greater canonical bytes.
    LastWriterWins,
    /// A set whose cell lists its members ascending: concurrent adds both
    /// land and a one-sided removal stands.
    AdditiveSet,
    /// A one-sided change stands; otherwise a value beats a clear beats
    /// absence, and only two different values conflict.
    PreferRicher,
}

impl AspectMerge {
    /// The worth-merge policy that decides this law. A counter's range is
    /// read with its sides.
    pub fn policy(self) -> MergePolicy {
        match self {
            Self::ThreeWay => MergePolicy::FailOnConflict,
            Self::Counter { .. } => MergePolicy::MonotonicCounter,
            Self::LastWriterWins => MergePolicy::LastWriterWins,
            Self::AdditiveSet => MergePolicy::AdditiveSet,
            Self::PreferRicher => MergePolicy::PreferRicher,
        }
    }
}

/// Whether the entity references an aspect's cell holds may leave their
/// row's partition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PartitionRule {
    /// A reference may point at any entity the writer may see.
    Free,
    /// Every referenced entity sits in the row's own disclosure scope; a
    /// write naming one in another scope is refused.
    Isolated,
}

type BoxDecoder = fn(&worth_value::Value, u8) -> Option<([f64; 3], [f64; 3])>;

/// One aspect: a group of fields stored and merged as one row.
#[derive(Clone, Debug)]
pub struct AspectDecl {
    id: SchemaAspectId,
    table: TableId,
    fields: Vec<FieldPolicy>,
    pub(super) group_slot: Option<usize>,
    pub(crate) index_sources: Box<[SchemaAspectId]>,
    pub(crate) spatial_axes: Option<u8>,
    pub(crate) spatial_bounds: Option<BoxDecoder>,
    merge: AspectMerge,
    manual: Option<ManualField>,
    partition: PartitionRule,
    public_projection: Option<u64>,
}

impl AspectDecl {
    /// This authored value and its presence are released to linked observers.
    #[must_use]
    pub fn public_projection(mut self, identity: u64) -> Self {
        self.public_projection = Some(identity);
        self
    }

    pub fn projection_identity(&self) -> Option<u64> {
        self.public_projection
            .filter(|_| self.policies() == [FieldPolicy::Open])
    }

    pub fn index_sources(&self) -> &[SchemaAspectId] {
        &self.index_sources
    }

    /// Projected grid fields are the six corners, then the optional key.
    /// Their sources are the exact box followed by that key.
    pub fn spatial_partition(&self) -> Option<SchemaAspectId> {
        self.spatial_axes
            .and_then(|_| self.index_sources.get(1).copied())
    }

    pub fn spatial_bounds(&self) -> Option<BoxDecoder> {
        self.spatial_bounds
    }

    pub fn group_slot(&self) -> Option<usize> {
        self.group_slot
    }

    pub fn spatial_axes(&self) -> Option<u8> {
        self.spatial_axes
    }

    /// An aspect of `table` whose fields carry `fields` disclosure policies,
    /// merged three-way as one value.
    pub fn fields(id: SchemaAspectId, table: TableId, fields: &[FieldPolicy]) -> Self {
        Self {
            id,
            table,
            fields: fields.to_vec(),
            group_slot: None,
            index_sources: Box::default(),
            spatial_axes: None,
            spatial_bounds: None,
            merge: AspectMerge::ThreeWay,
            manual: None,
            partition: PartitionRule::Free,
            public_projection: None,
        }
    }

    /// The ordered field aspects feeding this synthetic index aspect.
    /// For projected box corners, include the source dimension before
    /// padding. Recovery binds both even when the output ID stays the same.
    #[must_use]
    pub fn projected_from(
        mut self,
        sources: Box<[SchemaAspectId]>,
        spatial: Option<(u8, BoxDecoder)>,
    ) -> Self {
        self.index_sources = sources;
        self.spatial_axes = spatial.map(|(axes, _)| axes);
        self.spatial_bounds = spatial.map(|(_, decode)| decode);
        self
    }

    /// One field of `table` disclosed by `policy`, merged three-way.
    pub fn field(id: SchemaAspectId, table: TableId, policy: FieldPolicy) -> Self {
        Self::fields(id, table, &[policy])
    }

    /// A merge-additive counter of `table`, kept within `minimum..=maximum`.
    pub fn counter(id: SchemaAspectId, table: TableId, minimum: i64, maximum: i64) -> Self {
        Self::field(id, table, FieldPolicy::Open).merged(AspectMerge::Counter { minimum, maximum })
    }

    /// The aspect merged by `merge`.
    #[must_use]
    pub fn merged(mut self, merge: AspectMerge) -> Self {
        self.merge = merge;
        self
    }

    /// The aspect merged only by explicit resolution, as `field` says.
    #[must_use]
    pub fn manual(mut self, field: ManualField) -> Self {
        self.manual = Some(field);
        self
    }

    /// The aspect's entity references stay in their row's partition.
    #[must_use]
    pub fn isolated(mut self) -> Self {
        self.partition = PartitionRule::Isolated;
        self
    }

    pub fn manual_rule(&self) -> Option<&ManualField> {
        self.manual.as_ref()
    }

    pub fn partition(&self) -> PartitionRule {
        self.partition
    }

    /// Whether a source change of a row of this aspect escalates, over the
    /// row's base, target and source cells; the condition is evaluated only
    /// when `judged` (the merging principal reads the row) and the field is
    /// disclosed whenever its row is.
    pub fn escalated(
        &self,
        cells: (Option<&[Value]>, Option<&[Value]>, Option<&[Value]>),
        judged: bool,
    ) -> Option<&ManualField> {
        let open = self.field_policy(0) == Some(FieldPolicy::Open);
        (self.manual.as_ref()).filter(|field| field.escalates(cells, judged && open))
    }

    pub fn id(&self) -> SchemaAspectId {
        self.id
    }

    pub fn table(&self) -> TableId {
        self.table
    }

    pub fn width(&self) -> usize {
        self.fields.len()
    }

    pub fn merge(&self) -> AspectMerge {
        self.merge
    }

    /// The disclosure policy of field `index`, if the aspect has one.
    pub fn field_policy(&self, index: u32) -> Option<FieldPolicy> {
        self.fields.get(usize::try_from(index).ok()?).copied()
    }

    /// The disclosure policy of each field, in field order.
    pub fn policies(&self) -> &[FieldPolicy] {
        &self.fields
    }

    pub fn shape(&self) -> RowShape {
        RowShape::new(self.fields.iter().copied())
    }
}
