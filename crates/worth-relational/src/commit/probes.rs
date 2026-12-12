//! Index probes an action ran, kept so the writer fence can re-run them. A
//! spatial query reads cells of a derived index, not rows, so no row range
//! stands for it: the fence asks the current head the same question and
//! refuses the commit when the answer moved — including when the action's
//! own answer was empty and a racing commit put an entity in the box.

use worth_id::{EntityId, SchemaAspectId};
use worth_ptree::Aabb;

use crate::indexes::IndexSet;
use crate::schema::Schema;
use crate::{ConflictReason, Error};

#[derive(Clone, Debug, PartialEq)]
pub(super) enum IndexProbe {
    Spatial(SpatialProbe),
    Group {
        aspect: SchemaAspectId,
        owner: EntityId,
        bucket: i64,
        seen: (u64, i128),
    },
}

/// One spatial query and what the head the action began on answered.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct SpatialProbe {
    pub(super) aspect: SchemaAspectId,
    pub(super) query: Aabb,
    pub(super) seen: Vec<EntityId>,
}

/// The entities of the spatial `aspect` meeting `query` in `indexes`, in
/// id order.
pub(super) fn spatial_answer(
    schema: &Schema,
    indexes: &IndexSet,
    aspect: SchemaAspectId,
    query: &Aabb,
) -> Result<Vec<EntityId>, Error> {
    let mut found = indexes.spatial(schema, aspect, query)?.unwrap_or_default();
    found.sort_unstable();
    found.dedup();
    Ok(found)
}

/// Refuses when any probe answers differently on `now`.
pub(super) fn probes_hold(
    schema: &Schema,
    probes: &[IndexProbe],
    now: &IndexSet,
) -> Result<(), Error> {
    for probe in probes {
        let changed = match probe {
            IndexProbe::Spatial(p) => spatial_answer(schema, now, p.aspect, &p.query)? != p.seen,
            IndexProbe::Group {
                aspect,
                owner,
                bucket,
                seen,
            } => now.group_total(schema, schema.group_slot(*aspect)?, (*owner, *bucket))? != *seen,
        };
        if changed {
            return Err(Error::Conflict(ConflictReason::ReadSetChanged));
        }
    }
    Ok(())
}
