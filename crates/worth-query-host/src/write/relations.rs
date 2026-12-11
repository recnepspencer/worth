//! Identified edges: each edge of an identifiable relation is a row of its
//! own ([`RelationId`]) whose fields are its endpoints, then its payload,
//! beside the edge the graph laws judge. A rewire moves the endpoints and
//! the edge together; a payload edit writes one payload field; the two
//! touch different fields, so concurrent ones merge without conflict.

use worth_query_decl::{
    Declares, EntityRef, FieldRef, FieldType, IdentifiableRelation, RelationId, WorthRelation,
    Writes, WritesField,
};
use worth_value::Value;

use super::Draft;
use crate::Error;

/// The slots of an identified edge before its payload: `from`, `to`.
const ENDPOINTS: usize = 2;

/// An identified edge's endpoints, as typed references.
type Ends<R> = (
    EntityRef<<R as WorthRelation>::From>,
    EntityRef<<R as WorthRelation>::To>,
);

impl<P, A> Draft<'_, P, A> {
    /// Adds the `R` edge `from` → `to` carrying `payload`, and mints its id.
    pub fn relate_identified<R: IdentifiableRelation>(
        &mut self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
        payload: R,
    ) -> Result<RelationId<R>, Error>
    where
        P: Declares<R>,
        A: Writes<R>,
    {
        self.relate::<R>(from, to)?;
        let layout = self.core.lowered.layout(R::RELATION.table())?;
        let mut slots = vec![Some(Value::Entity(from.id())), Some(Value::Entity(to.id()))];
        slots.extend(payload.into_slots()?);
        let edge = self.create(layout, slots, None)?;
        Ok(RelationId::new(edge)?)
    }

    /// Moves edge `id` to `from` → `to`: the old edge leaves, the new one
    /// is judged by the relation's graph laws and the writer's rights on
    /// both new endpoints, and the endpoint fields move; the payload stays.
    pub fn rewire<R: IdentifiableRelation>(
        &mut self,
        id: RelationId<R>,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<(), Error>
    where
        P: Declares<R>,
        A: Writes<R>,
    {
        let (old_from, old_to) = self.endpoints(id)?;
        // An endpoint the writer may not see answers as the edge being
        // absent, never naming the endpoint.
        match self.unrelate::<R>(old_from, old_to) {
            Err(Error::NotFound(_)) => return Err(Error::NotFound(id.id())),
            unrelated => unrelated?,
        }
        self.relate::<R>(from, to)?;
        let layout = self.core.lowered.layout(R::RELATION.table())?;
        let before = self.stored_slots(layout, id.id())?;
        let mut after = before.clone();
        after.splice(
            ..ENDPOINTS,
            [Some(Value::Entity(from.id())), Some(Value::Entity(to.id()))],
        );
        self.store(layout, id.id(), (&before, None), (&after, None))
    }

    /// Sets payload field `field` of edge `id`.
    pub fn set_payload<R: IdentifiableRelation, T: FieldType, const I: u16>(
        &mut self,
        id: RelationId<R>,
        field: FieldRef<R, T, I>,
        value: T,
    ) -> Result<(), Error>
    where
        P: Declares<R>,
        A: WritesField<R, I>,
    {
        let layout = self.core.lowered.layout(R::RELATION.table())?;
        let slot = ENDPOINTS + field.index();
        self.set_slot(layout, (id.id(), slot), Some(value.to_value()?))
    }

    /// Removes edge `id`: its edge and its row.
    pub fn unrelate_identified<R: IdentifiableRelation>(
        &mut self,
        id: RelationId<R>,
    ) -> Result<(), Error>
    where
        P: Declares<R>,
        A: Writes<R>,
    {
        let (from, to) = self.endpoints(id)?;
        self.unrelate::<R>(from, to)?;
        self.tx.delete(id.id())?;
        Ok(())
    }

    /// Edge `id` as this attempt leaves it: its endpoints and payload, or
    /// `None` when absent or invisible; refused when a payload field it
    /// holds is withheld from the writer.
    pub fn edge<R: IdentifiableRelation>(
        &mut self,
        id: RelationId<R>,
    ) -> Result<Option<(EntityRef<R::From>, EntityRef<R::To>, R)>, Error>
    where
        P: Declares<R>,
    {
        let fields: Vec<usize> = (0..ENDPOINTS + R::FIELDS.len()).collect();
        let Some(slots) = self.read_slots((R::RELATION.table(), id.id()), &fields)? else {
            return Ok(None);
        };
        let (ends, payload) = slots.split_at(ENDPOINTS);
        let [Some(from), Some(to)] = ends else {
            return Err(Error::NotFound(id.id()));
        };
        let (from, to) = (EntityRef::from_value(from)?, EntityRef::from_value(to)?);
        Ok(Some((from, to, R::from_slots(payload)?)))
    }

    /// The stored endpoints of edge `id`, which the writer must see.
    fn endpoints<R: IdentifiableRelation>(&mut self, id: RelationId<R>) -> Result<Ends<R>, Error> {
        self.visible(id.id())?;
        let layout = self.core.lowered.layout(R::RELATION.table())?;
        let slots = self.stored_slots(layout, id.id())?;
        match slots.get(..ENDPOINTS) {
            Some([Some(from), Some(to)]) => {
                Ok((EntityRef::from_value(from)?, EntityRef::from_value(to)?))
            }
            _ => Err(Error::NotFound(id.id())),
        }
    }
}
