//! Row rules: declared shapes, exclusive aspect groups and single-row
//! business invariants.

use worth_id::{EntityId, SchemaAspectId};
use worth_value::Value;

use crate::rows::{aspect_key, DirectoryRow, Draft};
use crate::schema::Schema;
use crate::Error;

/// The fields written to `aspect` of `entity` fit its declaration.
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
    if fields.len() != decl.width() {
        return Err(Error::Shape {
            aspect,
            expected: decl.width(),
            found: fields.len(),
        });
    }
    if let crate::schema::AspectMerge::Counter { minimum, maximum } = decl.merge() {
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

/// The entity holds at most one aspect of each exclusive group, and every
/// aspect it holds satisfies its invariants.
pub(crate) fn check_entity(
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
    for invariant in schema.invariants() {
        if let Some(fields) = draft.get(&aspect_key(placement, entity, invariant.aspect))?
            && !(invariant.holds)(&fields)
        {
            return Err(Error::Invariant {
                name: invariant.name,
                entity,
            });
        }
    }
    Ok(())
}
