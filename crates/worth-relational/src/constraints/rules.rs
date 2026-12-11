//! Row rules: declared shapes, exclusive aspect groups and partition
//! isolation.

use worth_id::{EntityId, SchemaAspectId};
use worth_value::{GraphBreach, Value};

use crate::rows::{aspect_key, locate, DirectoryRow, Draft, RowKey};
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
/// draft, so the fence re-proves it; a reference to an entity the branch
/// does not hold is left to referential integrity.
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
        if let Some(at) = locate(draft, *target)?
            && at.scope != own.scope
        {
            return Err(Error::Law {
                law: GraphBreach::CrossContext,
                entity: key.entity(),
            });
        }
    }
    Ok(())
}
