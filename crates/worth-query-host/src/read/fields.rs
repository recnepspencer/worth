//! Field-grain reads of a pinned snapshot: a typed projection reads only
//! its own fields' aspects (one placement lookup, one bundle read), and a
//! partition's rows are one contiguous cluster scan.

use worth_authz::DisclosedField;
use worth_id::{EntityId, ScopeKey, TableId};
use worth_query_decl::{Declares, EntityRef, FieldDecl, WorthEntity, WorthProjection};
use worth_relational::cluster_of;
use worth_value::Value;

use super::PinnedSnapshot;
use crate::disclose::{disclose_row, DisclosedEntity, Pinned};
use crate::Error;

impl<P> PinnedSnapshot<P> {
    /// Projection `M` of row `id`: only `M`'s fields are disclosed and read,
    /// so [`PinnedSnapshot::aspects_read`] grows by exactly their number.
    /// [`Error::NotFound`] when the row is absent or invisible;
    /// [`Error::Withheld`] when a projected field is not disclosed in full.
    pub fn project<M: WorthProjection>(&self, id: EntityRef<M::Of>) -> Result<M, Error>
    where
        P: Declares<M::Of>,
    {
        let of = (<M::Of as WorthEntity>::ENTITY.table(), id.id());
        Ok(M::from_slots(&project(self.pinned(), of, M::FIELDS)?)?)
    }

    /// How many field aspects reads through this snapshot (and its clones)
    /// have disclosed: a projection charges exactly the fields it names.
    pub fn aspects_read(&self) -> Result<u64, Error> {
        Ok(self.pinned().view()?.aspects_read())
    }

    /// Every row of `E` in disclosure scope `scope` the reader may see, in
    /// entity order: one contiguous scan of the scope's cluster.
    pub fn partition<E: WorthEntity>(
        &self,
        scope: ScopeKey,
    ) -> Result<Vec<DisclosedEntity<E>>, Error>
    where
        P: Declares<E>,
    {
        let pinned = self.pinned();
        let layout = pinned.core.lowered.layout(E::ENTITY.table())?;
        let view = pinned.view()?;
        let mut rows = Vec::new();
        for entity in view.entities(layout.table, Some(cluster_of(scope)))? {
            if let Some((row, slots)) = disclose_row(&view, layout, entity)?
                && row.scope() == scope
            {
                rows.push(DisclosedEntity::new(entity, slots));
            }
        }
        Ok(rows)
    }
}

/// The values of `fields` of row `id` of `table`, each disclosed in full
/// or refused, and no other field's aspect read.
fn project(
    pinned: &Pinned,
    (table, id): (TableId, EntityId),
    fields: &[usize],
) -> Result<Vec<Option<Value>>, Error> {
    let layout = pinned.core.lowered.layout(table)?;
    let aspects = (fields.iter())
        .map(|field| layout.aspect_of(*field))
        .collect::<Result<Vec<_>, _>>()?;
    let view = pinned.view()?;
    let Some((_, verdicts)) = view.fields(id, &aspects)? else {
        return Err(Error::NotFound(id));
    };
    let mut slots = Vec::with_capacity(fields.len());
    for (field, verdict) in fields.iter().zip(verdicts) {
        let slot = layout.slots.get(*field).map(|slot| slot.disclosed(verdict));
        slots.push(match slot.transpose()?.flatten() {
            None => None,
            Some(DisclosedField::Value(value)) => Some(value),
            Some(_) => {
                let name = layout
                    .fields
                    .get(*field)
                    .map_or(layout.name, FieldDecl::name);
                return Err(Error::Withheld { field: name });
            }
        });
    }
    Ok(slots)
}
