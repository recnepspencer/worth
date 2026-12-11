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

/// Re-checks the isolated rows a departure from a scope can leave across
/// a partition: each entity of `departed` deleted or placed in another
/// scope than its base placement. A moved entity's own rows must name only
/// entities of its new scope, and no row may still name a departed entity
/// from the scope it left (a deleted entity is placed nowhere).
pub(super) fn check_departed(
    schema: &Schema,
    draft: &mut Draft,
    departed: &BTreeSet<EntityId>,
) -> Result<(), Error> {
    if departed.is_empty() {
        return Ok(());
    }
    let isolated = isolated_aspects(schema);
    if isolated.is_empty() {
        return Ok(());
    }
    for entity in departed {
        if let Some(placement) = locate(draft, *entity)? {
            check_rows_of(schema, draft, (*entity, placement), &isolated, |_| true)?;
        }
    }
    let names = |cell: &[Value]| {
        (cell.iter())
            .any(|value| matches!(value, Value::Entity(target) if departed.contains(target)))
    };
    check_isolated_rows(schema, draft, &isolated, names)
}

/// Checks every isolated row of the branch, as a program transition must.
pub(super) fn check_every_isolated(schema: &Schema, draft: &mut Draft) -> Result<(), Error> {
    let isolated = isolated_aspects(schema);
    check_isolated_rows(schema, draft, &isolated, |_| true)
}

/// The isolated aspects the schema declares, each with its table.
fn isolated_aspects(schema: &Schema) -> Vec<(SchemaAspectId, TableId)> {
    (schema.aspect_ids())
        .filter_map(|aspect| schema.aspect(aspect).ok())
        .filter(|decl| decl.partition() == PartitionRule::Isolated)
        .map(|decl| (decl.id(), decl.table()))
        .collect()
}

/// Checks each isolated row of every placed entity whose cell `chosen`
/// picks. A full scan: only a departure from a scope or a program
/// transition pays it.
fn check_isolated_rows(
    schema: &Schema,
    draft: &mut Draft,
    isolated: &[(SchemaAspectId, TableId)],
    chosen: impl Fn(&[Value]) -> bool,
) -> Result<(), Error> {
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
        check_rows_of(schema, draft, (entity, placement), isolated, &chosen)?;
    }
    Ok(())
}

/// Checks each isolated row of one placed entity whose cell `chosen` picks.
fn check_rows_of(
    schema: &Schema,
    draft: &mut Draft,
    (entity, placement): (EntityId, DirectoryRow),
    isolated: &[(SchemaAspectId, TableId)],
    chosen: impl Fn(&[Value]) -> bool,
) -> Result<(), Error> {
    for (aspect, table) in isolated {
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
    Ok(())
}
