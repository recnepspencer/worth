//! What a merge would land and where it conflicts, named by the program's
//! declarations: every field a merge changes or conflicts on is its own
//! aspect, and the lowering's one reverse registry names its entity and
//! field, so a reviewer reads `Account.label`, never an aspect id. A
//! resolution is chosen per field the same way, by its typed handle.

use std::sync::Arc;
use worth_authz::{DisclosedField, DisclosedRow};
use worth_id::EntityId;
use worth_query_decl::lowering::{FieldRef, FieldType, WorthEntity};
use worth_query_decl::{lowering::FieldId, EntityRef};
use worth_relational::{ConflictKind, LandedEdge as Edge, LandedRow as Row, MergeConflict};

use crate::home::Core;
use crate::Error;
use worth_query_settle::EntityLayout;

/// One field a merge would change on its target, with its disclosed value
/// before, at the source head and merged; `None` where the field holds
/// nothing (or the row is absent on that side).
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LandedRow {
    pub entity: EntityId,
    /// The declared entity the row belongs to.
    pub row: &'static str,
    /// The declared field.
    pub field: &'static str,
    pub before: Option<DisclosedField>,
    pub source: Option<DisclosedField>,
    pub after: Option<DisclosedField>,
}

/// One relation edge a merge would add to, or remove from, its target.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LandedEdge {
    pub from: EntityId,
    /// The declared relation, or for an owner edge the owned entity.
    pub relation: &'static str,
    pub to: EntityId,
    /// Added when `true`, removed when `false`.
    pub added: bool,
}

/// One declared field a merge could not decide on its own.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FieldConflict {
    pub(super) review: Arc<()>,
    pub(super) index: usize,
    id: FieldId,
    pub entity: EntityId,
    pub row: &'static str,
    pub field: &'static str,
    pub kind: ConflictKind,
}

impl FieldConflict {
    pub fn field_id(&self) -> FieldId {
        self.id
    }

    /// Match both the declared coordinate and the entity's table.
    pub fn is<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        field: FieldRef<E, T, I>,
    ) -> Option<EntityRef<E>> {
        (self.id == field.id()).then(|| EntityRef::new(self.entity).ok())?
    }
}

/// The field `aspect` of `entity` stores, through its layout's registry.
fn field_named(
    core: &Core,
    entity: EntityId,
    aspect: worth_id::SchemaAspectId,
) -> Option<(&EntityLayout, usize)> {
    let layout = core.lowered.layout(entity.table()).ok()?;
    Some((layout, layout.field_of(aspect)?))
}

/// The declared fields of `rows`; presence, key, owner and derived index
/// rows are not fields and are told by [`RowChange`](crate::RowChange).
pub(super) fn landed_rows(core: &Core, rows: Vec<Row>) -> Result<Vec<LandedRow>, Error> {
    let mut landed = Vec::with_capacity(rows.len());
    for row in rows {
        let Some((layout, field)) = field_named(core, row.entity, row.aspect) else {
            continue;
        };
        let (Some(decl), Ok(slot)) = (layout.fields().get(field), layout.slot(field)) else {
            continue;
        };
        let value = |side: &Option<DisclosedRow>| match side {
            Some(row) => slot.landed(row),
            None => Ok(None),
        };
        landed.push(LandedRow {
            entity: row.entity,
            row: layout.name(),
            field: decl.name(),
            before: value(&row.before)?,
            source: value(&row.source)?,
            after: value(&row.after)?,
        });
    }
    Ok(landed)
}

/// `edges` named by their declared relations; an edge of a relation the
/// program does not declare is not listed.
pub(super) fn landed_edges(core: &Core, edges: Vec<Edge>) -> Vec<LandedEdge> {
    (edges.into_iter())
        .filter_map(|edge| {
            Some(LandedEdge {
                from: edge.from,
                relation: core.lowered.relation_name(edge.relation.get())?,
                to: edge.to,
                added: edge.added,
            })
        })
        .collect()
}

/// The conflicts of `conflicts` on declared fields, named.
pub(super) fn field_conflicts(
    core: &Core,
    conflicts: &[MergeConflict],
    review: &Arc<()>,
) -> Vec<FieldConflict> {
    (conflicts.iter())
        .enumerate()
        .filter_map(|(index, conflict)| {
            if conflict.edited_side().is_some() || conflict.kind() == ConflictKind::Law {
                return None;
            }
            let (layout, field) = field_named(core, conflict.entity(), conflict.aspect())?;
            Some(FieldConflict {
                review: review.clone(),
                index,
                id: FieldId::new(layout.name(), u16::try_from(field).ok()?),
                entity: conflict.entity(),
                row: layout.name(),
                field: layout.fields().get(field)?.name(),
                kind: conflict.kind(),
            })
        })
        .collect()
}
