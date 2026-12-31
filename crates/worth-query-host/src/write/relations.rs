//! Identified edges: each edge of an identifiable relation is a row of its
//! own ([`RelationId`]) holding its endpoints in one aspect and each
//! payload field in its own. The edge the graph laws judge follows that
//! row as the commit seals, so a merge never leaves them apart: a rewire
//! writes the endpoints, a payload edit one payload field, and the two
//! merge apart, while two concurrent rewires of one edge conflict.

use worth_id::{EntityId, SchemaAspectId};
use worth_query_decl::lowering::{
    Declares, FieldRef, FieldType, IdentifiableRelation, ProgramScope, Reads, Relation, RelationId,
    WorthRelation, WritableField, Writes, WritesField,
};
use worth_query_decl::EntityRef;
use worth_value::Value;

use super::Draft;
use crate::Error;

/// An identified edge's endpoints, as typed references.
type Ends<R> = (
    EntityRef<<R as WorthRelation>::From>,
    EntityRef<<R as WorthRelation>::To>,
);

impl<P: ProgramScope, A> Draft<'_, P, A> {
    #[inline]
    pub(crate) fn relate_identified_inner<R: IdentifiableRelation>(
        &mut self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
        payload: R,
    ) -> Result<RelationId<R>, Error>
    where
        P: Declares<Relation, R>,
        A: Writes<R>,
    {
        self.inner.relate_identified::<R>(from, to, payload)
    }

    #[inline]
    pub(crate) fn rewire_inner<R: IdentifiableRelation>(
        &mut self,
        id: RelationId<R>,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<(), Error>
    where
        P: Declares<Relation, R>,
        A: Writes<R>,
    {
        self.inner.rewire::<R>(id, from, to)
    }

    #[inline]
    pub(crate) fn set_payload_inner<
        R: IdentifiableRelation + WritableField<I, A>,
        T: FieldType,
        const I: u16,
    >(
        &mut self,
        id: RelationId<R>,
        field: FieldRef<R, T, I>,
        value: T,
    ) -> Result<(), Error>
    where
        P: Declares<Relation, R>,
        A: WritesField<R, I>,
    {
        self.inner.set_payload::<R, T, I>(id, field, value)
    }

    #[inline]
    pub(crate) fn unrelate_identified_inner<R: IdentifiableRelation>(
        &mut self,
        id: RelationId<R>,
    ) -> Result<(), Error>
    where
        P: Declares<Relation, R>,
        A: Writes<R>,
    {
        self.inner.unrelate_identified::<R>(id)
    }

    #[inline]
    pub(crate) fn edge_inner<R: IdentifiableRelation>(
        &mut self,
        id: RelationId<R>,
    ) -> Result<Option<(EntityRef<R::From>, EntityRef<R::To>, R)>, Error>
    where
        P: Declares<Relation, R>,
        A: Reads<R>,
    {
        self.inner.edge::<R>(id)
    }
}

impl crate::write::DraftCore<'_> {
    pub(super) fn relate_identified<R: IdentifiableRelation>(
        &mut self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
        payload: R,
    ) -> Result<RelationId<R>, Error> {
        self.visible(from.id())?;
        self.visible(to.id())?;
        let layout = self.core.lowered.layout(R::RELATION.table())?;
        let edge = self
            .field_stage()
            .create(layout, payload.into_slots()?, None)?;
        self.place::<R>(edge, (from.id(), to.id()))?;
        Ok(RelationId::new(edge)?)
    }

    pub(super) fn rewire<R: IdentifiableRelation>(
        &mut self,
        id: RelationId<R>,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<(), Error> {
        self.endpoints(id)?;
        self.visible(from.id())?;
        self.visible(to.id())?;
        self.place::<R>(id.id(), (from.id(), to.id()))
    }

    pub(super) fn set_payload<R: IdentifiableRelation, T: FieldType, const I: u16>(
        &mut self,
        id: RelationId<R>,
        field: FieldRef<R, T, I>,
        value: T,
    ) -> Result<(), Error> {
        let layout = self.core.lowered.layout(R::RELATION.table())?;
        self.field_stage()
            .set_slot(layout, (id.id(), field.index()), value.write_slot()?)
    }

    pub(super) fn unrelate_identified<R: IdentifiableRelation>(
        &mut self,
        id: RelationId<R>,
    ) -> Result<(), Error> {
        self.endpoints(id)?;
        self.field_stage().check_delete_guarded_fields(id.id())?;
        self.log.wrote(R::RELATION.name(), self.active_action);
        self.tx.delete(id.id())?;
        Ok(())
    }

    pub(super) fn edge<R: IdentifiableRelation>(
        &mut self,
        id: RelationId<R>,
    ) -> Result<Option<(EntityRef<R::From>, EntityRef<R::To>, R)>, Error> {
        let fields: Vec<usize> = (0..R::FIELDS.len()).collect();
        let Some(payload) = self
            .fields()?
            .read_slots((R::RELATION.table(), id.id()), &fields)?
        else {
            return Ok(None);
        };
        let (from, to) = self.stored_ends::<R>(id.id())?;
        Ok(Some((from, to, R::from_slots(&payload)?)))
    }

    /// The endpoints of edge `id`, which the writer must see with both its
    /// endpoints: an endpoint it may not see answers as the edge being
    /// absent, never naming the endpoint.
    fn endpoints<R: IdentifiableRelation>(&mut self, id: RelationId<R>) -> Result<Ends<R>, Error> {
        self.visible(id.id())?;
        let (from, to) = self.stored_ends::<R>(id.id())?;
        for end in [from.id(), to.id()] {
            match self.visible(end) {
                Err(ref e) if e.not_found().is_some() => {
                    return Err(Error::not_found_entity(id.id()))
                }
                seen => seen?,
            }
        }
        Ok((from, to))
    }

    /// The endpoints row `edge` holds.
    fn stored_ends<R: IdentifiableRelation>(&mut self, edge: EntityId) -> Result<Ends<R>, Error> {
        let aspect = self.endpoints_aspect::<R>()?;
        match self.tx.get(edge, aspect)?.as_deref() {
            Some([from, to]) => Ok((EntityRef::from_value(from)?, EntityRef::from_value(to)?)),
            _ => Err(Error::not_found_entity(edge)),
        }
    }

    /// Writes `ends` into row `edge`'s endpoints aspect.
    fn place<R: IdentifiableRelation>(
        &mut self,
        edge: EntityId,
        (from, to): (EntityId, EntityId),
    ) -> Result<(), Error> {
        let aspect = self.endpoints_aspect::<R>()?;
        let ends = vec![Value::Entity(from), Value::Entity(to)];
        self.tx.put(edge, aspect, ends)?;
        self.log.wrote(R::RELATION.name(), self.active_action);
        Ok(())
    }

    fn endpoints_aspect<R: IdentifiableRelation>(&self) -> Result<SchemaAspectId, Error> {
        let layout = self.core.lowered.layout(R::RELATION.table())?;
        layout.endpoints().ok_or(Error::unsupported(
            R::RELATION.name(),
            "the relation is not identifiable",
        ))
    }
}
