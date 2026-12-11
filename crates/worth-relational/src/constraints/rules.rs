//! Row rules: declared shapes, exclusive aspect groups and partition
//! isolation.

use std::collections::BTreeSet;

use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_value::{GraphBreach, Value};

use crate::rows::{aspect_key, locate, DirectoryRow, Draft, RowKey, Scope, SystemCluster};
use crate::schema::{AspectMerge, PartitionRule, Schema};
use crate::Error;

/// The fields written to `aspect` of `entity` fit its declaration: a
/// record writes exactly its width, an empty cell is a single field's
/// clear tombstone, and an additive set writes one value per member.
pub(crate) fn check_shape(
    schema: &Schema,
    entity: EntityId,
    aspect: SchemaAspectId,
    fields: &[Value],
) -> Result<(), Error> {
    let decl = schema.aspect(aspect)?;
    if decl.table() != entity.table() {
        return Err(Error::WrongTable {
            expected: decl.table(),
            found: entity.table(),
        });
    }
    let fits = match decl.merge() {
        AspectMerge::AdditiveSet => true,
        AspectMerge::Counter { .. } => fields.len() == 1,
        AspectMerge::ThreeWay | AspectMerge::LastWriterWins | AspectMerge::PreferRicher => {
            fields.len() == decl.width() || (fields.is_empty() && decl.width() == 1)
        }
    };
    if !fits {
        return Err(Error::Shape {
            aspect,
            expected: decl.width(),
            found: fields.len(),
        });
    }
    if let AspectMerge::Counter { minimum, maximum } = decl.merge() {
        let in_range = matches!(
            fields.first(),
            Some(Value::Int(count)) if (minimum..=maximum).contains(count)
        );
        if !in_range {
            return Err(Error::Invariant {
                name: "counter within its declared range",
                entity,
            });
        }
    }
    Ok(())
}

/// The entity holds at most one aspect of each exclusive group.
pub(super) fn check_entity(
    schema: &Schema,
    draft: &mut Draft,
    entity: EntityId,
    placement: DirectoryRow,
) -> Result<(), Error> {
    for group in schema.one_of() {
        let mut present = 0;
        for aspect in group {
            if draft.contains(&aspect_key(placement, entity, *aspect))? {
                present += 1;
            }
        }
        if present > 1 {
            return Err(Error::OneOf { entity });
        }
    }
    Ok(())
}

/// A written row of an isolated aspect names only entities placed in its
/// own entity's disclosure scope. Each placement is read through the
/// draft, so the fence re-proves it. A reference to an entity the branch
/// does not place is refused too: it shares no partition, and an insert
/// could later place it in any.
pub(super) fn check_isolated(
    schema: &Schema,
    draft: &mut Draft,
    key: &RowKey,
    cell: &[Value],
) -> Result<(), Error> {
    let isolated =
        (schema.aspect(key.aspect())).is_ok_and(|decl| decl.partition() == PartitionRule::Isolated);
    if !isolated {
        return Ok(());
    }
    let Some(own) = locate(draft, key.entity())? else {
        return Ok(());
    };
    for value in cell {
        let Value::Entity(target) = value else {
            continue;
        };
        match locate(draft, *target)? {
            Some(at) if at.scope == own.scope => {}
            _ => {
                return Err(Error::Law {
                    law: GraphBreach::CrossContext,
                    entity: key.entity(),
                })
            }
        }
    }
    Ok(())
}

/// Re-checks every isolated row naming an entity of `moved`, each now
/// placed in another scope than its base placement: a reference written
/// beside its target must not be left across a partition by the move.
pub(super) fn check_referrers(
    schema: &Schema,
    draft: &mut Draft,
    moved: &BTreeSet<EntityId>,
) -> Result<(), Error> {
    if moved.is_empty() {
        return Ok(());
    }
    let names = |cell: &[Value]| {
        (cell.iter()).any(|value| matches!(value, Value::Entity(target) if moved.contains(target)))
    };
    check_isolated_rows(schema, draft, names)
}

/// Checks every isolated row of the branch, as a program transition must.
pub(super) fn check_every_isolated(schema: &Schema, draft: &mut Draft) -> Result<(), Error> {
    check_isolated_rows(schema, draft, |_| true)
}

/// Checks each isolated row of every placed entity whose cell `chosen`
/// picks. A full scan: only a scope move or a program transition pays it.
fn check_isolated_rows(
    schema: &Schema,
    draft: &mut Draft,
    chosen: impl Fn(&[Value]) -> bool,
) -> Result<(), Error> {
    let isolated: Vec<(SchemaAspectId, TableId)> = (schema.aspect_ids())
        .filter_map(|aspect| schema.aspect(aspect).ok())
        .filter(|decl| decl.partition() == PartitionRule::Isolated)
        .map(|decl| (decl.id(), decl.table()))
        .collect();
    if isolated.is_empty() {
        return Ok(());
    }
    let mut placed = Vec::new();
    let directory = RowKey::cluster_range(Scope::Branch, SystemCluster::Directory.id());
    draft.scan(&directory, |key, cell| {
        placed.push((key.entity(), cell.clone()))
    })?;
    for (entity, directory) in placed {
        let placement = DirectoryRow::decode(&directory)?;
        for (aspect, table) in &isolated {
            if *table != entity.table() {
                continue;
            }
            let key = aspect_key(placement, entity, *aspect);
            if let Some(cell) = draft.get(&key)?
                && chosen(&cell)
            {
                check_isolated(schema, draft, &key, &cell)?;
            }
        }
    }
    Ok(())
}
