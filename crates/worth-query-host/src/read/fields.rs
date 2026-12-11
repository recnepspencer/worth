//! Field-grain reads of a pinned snapshot: a typed projection reads only
//! its own fields' aspects (one placement lookup, one bundle read), and a
//! partition's rows are one contiguous cluster scan.

use worth_authz::DisclosedField;
use worth_id::{EntityId, ScopeKey, TableId};
use worth_query_decl::{
    disclosed_slot, Declares, Disclosed, EntityRef, FieldDecl, FieldRef, FieldType, FormulaField,
    WorthEntity, WorthProjection,
};
use worth_relational::cluster_of;
use worth_value::Value;

use super::PinnedSnapshot;
use crate::disclose::{disclose_row, DisclosedEntity, Pinned};
use crate::schema::FieldSlot;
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

    /// Field `index` of row `id` as the reader is disclosed it: one aspect
    /// read; `None` when the field, or the row, is absent or invisible.
    pub(crate) fn disclosed_field<E: WorthEntity>(
        &self,
        id: EntityRef<E>,
        index: usize,
    ) -> Result<Option<DisclosedField>, Error> {
        let layout = self.pinned().core.lowered.layout(E::ENTITY.table())?;
        let slot = layout.slots.get(index).copied();
        let slot = slot.ok_or(Error::unsupported(layout.name, "a declared field"))?;
        self.disclosed_cell(id.id(), slot)
    }

    /// The value formula field `field` of row `id` evaluates to, as the
    /// reader is disclosed it: disclosed exactly as the formula's source.
    /// Absent until the commit writing the formula settles it, and when it
    /// fails to evaluate.
    pub fn evaluated<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, FormulaField<T>, I>,
    ) -> Result<Disclosed<T>, Error>
    where
        P: Declares<E>,
    {
        let layout = self.pinned().core.lowered.layout(E::ENTITY.table())?;
        let aspect = layout.evaluated.get(&field.index()).copied();
        let aspect = aspect.ok_or(Error::unsupported(layout.name, "a formula field"))?;
        let slot = self.disclosed_cell(
            id.id(),
            FieldSlot {
                aspect,
                members: None,
            },
        )?;
        Ok(disclosed_slot(slot.as_ref(), field.name())?)
    }

    fn disclosed_cell(
        &self,
        id: EntityId,
        slot: FieldSlot,
    ) -> Result<Option<DisclosedField>, Error> {
        let view = self.pinned().view()?;
        let Some((_, verdicts)) = view.fields(id, &[slot.aspect])? else {
            return Ok(None);
        };
        match verdicts.into_iter().next() {
            Some(verdict) => slot.disclosed(verdict),
            None => Ok(None),
        }
    }

    /// How many field aspects reads through this snapshot (and its clones)
    /// have disclosed: a projection charges exactly the fields it names.
    pub fn aspects_read(&self) -> Result<u64, Error> {
        Ok(self.pinned().view()?.aspects_read())
    }

    /// Every row of `E` in disclosure scope `scope` the reader may see, in
    /// entity order: one contiguous scan of the scope's cluster, or for a
    /// co-disclosure class, whose rows sit in their owners' clusters, of
    /// the table.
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
        // A class's rows sit in their owners' clusters, not the scope's.
        let cluster = layout.class.is_none().then(|| cluster_of(scope));
        for entity in view.entities(layout.table, cluster)? {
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
