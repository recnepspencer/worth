//! Required derived outputs: pure producers whose results are materialized as
//! rows (inline fields or a blob reference) in the same visible revision as
//! the inputs they were computed from. Every entity of the output aspect's
//! table has one output per declaration, kept current by the branch's
//! long-lived dependency graph.

use std::sync::Arc;

use worth_id::{EntityId, SchemaAspectId};
use worth_value::Value;

use super::{AspectDecl, Catalog, DerivedReads, Schema, Unproduced};
use crate::Error;

/// What a producer returns.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DerivedOutput {
    /// Stored as the output aspect's fields.
    Inline(Vec<Value>),
    /// Stored in the home's blob store; the output aspect holds one `Blob` field.
    Blob(Vec<u8>),
    /// No row: the output aspect is removed (a projection whose inputs are
    /// incomplete).
    Absent,
}

/// A pure producer: what it reads through [`DerivedReads`] is exactly what
/// its output depends on, wherever the reads lead.
pub type Producer = Arc<
    dyn Fn(&mut DerivedReads<'_, '_>, EntityId) -> Result<DerivedOutput, Unproduced> + Send + Sync,
>;

type Fixed =
    Arc<dyn Fn(EntityId, &[Option<&[Value]>]) -> Result<DerivedOutput, String> + Send + Sync>;

/// Ordering is schema data, shared by evaluation and checkpoint admission.
#[derive(Clone, Copy)]
pub(crate) enum Order {
    Unranked,
    Index(SchemaAspectId),
    Ranked {
        field: SchemaAspectId,
        owner: SchemaAspectId,
        stage: u16,
    },
}

/// One tier-one materialized output.
#[derive(Clone)]
pub struct DerivedDecl {
    pub(crate) output: SchemaAspectId,
    pub(crate) producer: Producer,
    pub(crate) fixed: Option<Fixed>,
    pub(crate) order: Order,
}

impl DerivedDecl {
    /// An output of `output`'s table computed from fixed `inputs` of the
    /// same entity, absent ones `None`, in declared order.
    pub fn new(
        output: SchemaAspectId,
        inputs: &[SchemaAspectId],
        producer: impl Fn(EntityId, &[Option<&[Value]>]) -> Result<DerivedOutput, String>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        let inputs = inputs.to_vec();
        let fixed: Fixed = Arc::new(producer);
        let producer = fixed.clone();
        let mut decl = Self::tracked(output, move |reads, entity| {
            let fields = inputs
                .iter()
                .map(|aspect| reads.get(entity, *aspect))
                .collect::<Result<Vec<_>, _>>()?;
            let views: Vec<Option<&[Value]>> = fields.iter().map(|cell| cell.as_deref()).collect();
            producer(entity, &views).map_err(Unproduced::refused)
        });
        decl.fixed = Some(fixed);
        decl
    }

    /// An output of `output`'s table computed by `producer`, which reads
    /// whatever it needs — other aspects, other entities through pointer
    /// fields, whole clusters, other derived outputs — through the tracked
    /// [`DerivedReads`]. Only what it read re-evaluates it.
    pub fn tracked(
        output: SchemaAspectId,
        producer: impl for<'r, 'g> Fn(&mut DerivedReads<'r, 'g>, EntityId) -> Result<DerivedOutput, Unproduced>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        Self {
            output,
            producer: Arc::new(producer),
            fixed: None,
            order: Order::Unranked,
        }
    }

    pub fn output(&self) -> SchemaAspectId {
        self.output
    }
}

/// Validate the entire order before a home can declare even its first row.
pub(super) fn validate_orders<'c>(
    catalog: &'c Catalog,
    aspect: &impl Fn(&SchemaAspectId) -> Result<&'c AspectDecl, Error>,
) -> Result<(), Error> {
    let mut indexes = std::collections::BTreeMap::new();
    let authored = |field, table| {
        catalog
            .aspects
            .get(&field)
            .is_some_and(|a| a.table() == table && a.width() == 1)
            && !catalog.derived.iter().any(|d| d.output == field)
    };
    for decl in &catalog.derived {
        if let Order::Index(field) = decl.order {
            let aspect = aspect(&decl.output)?;
            let table = aspect.table();
            if catalog.classes.child(table).is_none()
                || !authored(field, table)
                || *aspect.index_sources != [field]
            {
                return Err(Error::Schema(
                    "rank requires an authored field on an owned table",
                ));
            }
            if indexes.insert(table, field).is_some() {
                return Err(Error::Schema("one rank index per subject table"));
            }
        }
    }
    let mut owners = std::collections::BTreeMap::new();
    for decl in &catalog.derived {
        if let Order::Ranked { field, owner, .. } = decl.order {
            let table = aspect(&decl.output)?.table();
            if indexes.get(&table) != Some(&field)
                || !authored(owner, table)
                || owners
                    .insert(table, owner)
                    .is_some_and(|prior| prior != owner)
            {
                return Err(Error::Schema(
                    "ranked outputs require one shared index and owner",
                ));
            }
        }
    }
    Ok(())
}

impl Schema {
    pub(super) fn stage(&self, output: SchemaAspectId) -> Option<u16> {
        self.0.stages.get(&output).copied()
    }
}
