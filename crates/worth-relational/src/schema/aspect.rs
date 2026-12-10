//! Aspect declarations: the field shape a row of the aspect holds, its
//! disclosure policies, and how a three-way merge reconciles it.

use worth_authz::{FieldPolicy, RowShape};
use worth_id::{SchemaAspectId, TableId};
use worth_value::Value;

use super::manual::ManualField;

/// How concurrent edits to one aspect of one entity merge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AspectMerge {
    /// Equal edits agree, one-sided edits win, both-sided edits conflict.
    Fields,
    /// A one-field `Int` counter: both sides' deltas add, within the range.
    Counter { minimum: i64, maximum: i64 },
}

/// One aspect: a group of fields stored and merged as one row.
#[derive(Clone, Debug)]
pub struct AspectDecl {
    id: SchemaAspectId,
    table: TableId,
    fields: Vec<FieldPolicy>,
    merge: AspectMerge,
    manual: Vec<ManualField>,
}

impl AspectDecl {
    /// An aspect of `table` whose fields carry `fields` disclosure policies.
    pub fn fields(id: SchemaAspectId, table: TableId, fields: &[FieldPolicy]) -> Self {
        Self {
            id,
            table,
            fields: fields.to_vec(),
            merge: AspectMerge::Fields,
            manual: Vec::new(),
        }
    }

    /// A merge-additive counter of `table`, kept within `minimum..=maximum`.
    pub fn counter(id: SchemaAspectId, table: TableId, minimum: i64, maximum: i64) -> Self {
        Self {
            id,
            table,
            fields: vec![FieldPolicy::Open],
            merge: AspectMerge::Counter { minimum, maximum },
            manual: Vec::new(),
        }
    }

    /// The aspect with `field` merged only by explicit resolution.
    #[must_use]
    pub fn manual(mut self, field: ManualField) -> Self {
        self.manual.push(field);
        self
    }

    pub fn manual_fields(&self) -> &[ManualField] {
        &self.manual
    }

    /// Every manual field a source change of a row of this aspect
    /// escalates, over the row's base, target and source cells; a field's
    /// condition is evaluated only when `judged` (the merging principal
    /// reads the row) and the field is disclosed whenever its row is.
    pub(crate) fn escalated<'s>(
        &'s self,
        cells: (
            Option<&'s [Value]>,
            Option<&'s [Value]>,
            Option<&'s [Value]>,
        ),
        judged: bool,
    ) -> impl Iterator<Item = &'s ManualField> + 's {
        self.manual.iter().filter(move |field| {
            let open = self.field_policy(field.index) == Some(FieldPolicy::Open);
            field.escalates(cells, judged && open)
        })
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
    pub(crate) fn field_policy(&self, index: u32) -> Option<FieldPolicy> {
        self.fields.get(usize::try_from(index).ok()?).copied()
    }

    pub(crate) fn shape(&self) -> RowShape {
        RowShape::new(self.fields.iter().copied())
    }
}
