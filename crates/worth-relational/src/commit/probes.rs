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

/// One spatial query and what the head the action began on answered.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SpatialProbe {
    pub(crate) aspect: SchemaAspectId,
    pub(crate) query: Aabb,
    pub(crate) seen: Vec<EntityId>,
}

/// The entities of the spatial `aspect` meeting `query` in `indexes`, in
/// id order.
pub(crate) fn spatial_answer(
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
pub(crate) fn probes_hold(
    schema: &Schema,
    probes: &[SpatialProbe],
    now: &IndexSet,
) -> Result<(), Error> {
    for probe in probes {
        if spatial_answer(schema, now, probe.aspect, &probe.query)? != probe.seen {
            return Err(Error::Conflict(ConflictReason::ReadSetChanged));
        }
    }
    Ok(())
}
