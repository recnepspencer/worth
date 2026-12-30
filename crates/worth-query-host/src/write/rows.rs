//! Typed row writes: inserts, replacements, single fields, counters,
//! deletions and relation edges, each one the action declares.

use worth_id::{EntityId, ScopeKey};
use worth_query_decl::{
    Counter, Declares, Entity, EntityRef, FieldRef, FieldType, FormulaField, Relation,
    UnboundRelation, WorthEntity, WorthOwned, WorthPrincipal, WritableField, Writes, WritesField,
};
use worth_value::Value;

use super::{draft::Placement, Draft};
use crate::home::PrincipalId;
use crate::schema::{EntityLayout, Written};
use crate::Error;

/// A typed source slot, without a caller-supplied digest or storage key.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EffectField {
    entity: EntityId,
    index: usize,
}

impl EffectField {
    pub fn new<E: WorthEntity, F: crate::BlobSlot, const I: u16>(
        id: EntityRef<E>,
        field: FieldRef<E, F, I>,
    ) -> Self {
        Self {
            entity: id.id(),
            index: field.index(),
        }
    }
}

impl<P: worth_query_decl::WorthProgram, A> Draft<'_, P, A> {
    /// Resolve a governed attachment in this attempt for a typed effect.
    #[inline]
    pub fn effect_input(
        &mut self,
        field: EffectField,
        agent: PrincipalId,
        purpose: crate::PurposeId,
    ) -> Result<crate::EffectInput, Error> {
        self.inner.effect_input(field, agent, purpose)
    }
}

impl<P, A> Draft<'_, P, A> {
    /// Inserts `row` as a new entity.
    #[inline]
    pub fn insert<E: WorthEntity<Origin: worth_query_decl::Unpacked>>(
        &mut self,
        row: E,
    ) -> Result<EntityRef<E>, Error>
    where
        P: Declares<Entity, E>,
        A: Writes<E>,
    {
        self.inner.insert::<E>(row)
    }

    /// Inserts `row` as the entity `key` names in the draft's scope
    /// ([`EditStage::insert_keyed`](super::EditStage::insert_keyed)).
    #[inline]
    pub fn insert_keyed<E: WorthEntity<Origin: worth_query_decl::Unpacked>>(
        &mut self,
        key: &[u8],
        row: E,
    ) -> Result<EntityRef<E>, Error>
    where
        P: Declares<Entity, E>,
        A: Writes<E>,
    {
        self.inner.insert_keyed::<E>(key, row)
    }

    /// Inserts a keyed row disclosed through the action subject and every
    /// additional witness. The subject, key and canonical set name the row.
    #[inline]
    pub fn insert_witnessed<E: WorthEntity<Origin: worth_query_decl::Unpacked>>(
        &mut self,
        key: &[u8],
        row: E,
        witnesses: &[EntityId],
    ) -> Result<EntityRef<E>, Error>
    where
        P: Declares<Entity, E>,
        A: Writes<E>,
    {
        self.inner.insert_witnessed::<E>(key, row, witnesses)
    }

    /// Inserts a child under a semantic key local to this owner occurrence.
    #[inline]
    pub fn insert_class_child_keyed<
        E: worth_query_decl::ClassChild<Origin: worth_query_decl::Unpacked>,
    >(
        &mut self,
        owner: EntityRef<E::Owner>,
        key: &[u8],
        row: E,
    ) -> Result<EntityRef<E>, Error>
    where
        P: Declares<Entity, E>,
        A: Writes<E>,
    {
        self.inner
            .insert_class_child_keyed::<E>(owner, key, row.into_slots()?)
    }

    /// Insert the immutable root inside packed admission.
    #[doc(hidden)]
    pub fn insert_output_answer<R: worth_query_decl::FamilyRoot>(
        &mut self,
        _: R::Permit,
        row: R,
    ) -> Result<EntityRef<R>, Error>
    where
        P: Declares<Entity, R>,
        A: Writes<R>,
    {
        self.inner.insert(row)
    }

    /// Retire this family while retaining its directory and payloads.
    pub fn retire_family<R: worth_query_decl::FamilyRoot>(
        &mut self,
        id: EntityRef<R>,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, R>,
        A: Writes<R>,
    {
        let layout = self.inner.core.lowered.layout(R::ENTITY.table())?;
        self.inner.field_stage().set_slot(
            layout,
            (id.id(), R::ACTIVE_FIELD.index()),
            bool::write_slot(false)?,
        )
    }

    /// Bind an admitted packed ticket to its owner-relative occurrence.
    /// The job host alone can construct a declared part's permit.
    #[doc(hidden)]
    pub fn insert_output_part<C: worth_query_decl::FamilyPart>(
        &mut self,
        _: C::Permit,
        owner: EntityRef<C::Owner>,
        key: C::Key,
        metadata: C::Metadata,
        ticket: crate::StagedBlobId,
    ) -> Result<C, Error>
    where
        P: Declares<Entity, C>,
        A: Writes<C>,
    {
        use worth_query_decl::PartKey;
        let slots = C::metadata_slots(owner, key, metadata)?;
        let id = self.inner.insert_class_child_keyed::<C>(
            owner,
            &key.coordinate().to_le_bytes(),
            slots,
        )?;
        let attached = self.inner.attach_blob(id, C::PAYLOAD, ticket)?;
        let blob = worth_store::BlobId::from_bytes(attached.chunk_root());
        let bytes = self.inner.core.rel.blobs().read_all(blob)?;
        worth_value::decode_admitted::<C::Payload>(&bytes, worth_value::DecodeBudget::STORED)?;
        self.row(id)
    }

    /// Clear only a releasable part after the owner has retired.
    #[doc(hidden)]
    pub fn release_output_part<C, T>(&mut self, _: C::Permit, id: EntityRef<C>) -> Result<(), Error>
    where
        C: worth_query_decl::FamilyPart<Slot = Option<worth_query_decl::BlobField<T>>, Payload = T>,
        T: FieldType + worth_query_decl::WorthBinaryValue,
        P: Declares<Entity, C>,
        A: Writes<C>,
    {
        let layout = self.inner.core.lowered.layout(C::ENTITY.table())?;
        self.inner
            .field_stage()
            .set_slot(layout, (id.id(), C::PAYLOAD.index()), None)
    }

    /// Places registered principal `principal` on the branch as `row` of
    /// the program's principal entity, under the very id the home
    /// registered it as, so relations and path rules reach the principal
    /// itself. Its standing stays the home's: deleting or rewinding the
    /// row removes only its placement and edges on this branch. A
    /// principal never registered refuses as absent, and so does one
    /// already placed where the writer cannot see it.
    #[inline]
    pub fn place_principal<E: WorthPrincipal>(
        &mut self,
        principal: PrincipalId,
        row: E,
    ) -> Result<EntityRef<E>, Error>
    where
        P: Declares<Entity, E>,
        A: Writes<E>,
    {
        self.inner.place_principal::<E>(principal, row)
    }

    /// Inserts `row` owned by `parent`: deleting the parent deletes it, and
    /// its owned key is unique under the parent.
    #[inline]
    pub fn insert_owned<E: WorthOwned>(
        &mut self,
        parent: EntityRef<E::Parent>,
        row: E,
    ) -> Result<EntityRef<E>, Error>
    where
        P: Declares<Entity, E>,
        A: Writes<E>,
    {
        self.inner.insert_owned::<E>(parent, row)
    }

    /// Moves owned row `id` under `parent` in one write: its owner edge
    /// leaves the old parent for the new one, and its owned key and every
    /// field move with it (refused when the key is taken under `parent`).
    /// The spine admits the write on the row and on both parents, so a
    /// writer refused either parent cannot move it, and keeps an owned row
    /// in its parent's partition; an ownership cycle among entity types
    /// does not compile, so no row becomes its own ancestor. Moving a row
    /// under its current parent changes nothing, but is authorized alike.
    #[inline]
    pub fn reparent<E: WorthOwned>(
        &mut self,
        id: EntityRef<E>,
        parent: EntityRef<E::Parent>,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, E>,
        A: Writes<E>,
    {
        self.inner.reparent::<E>(id, parent)
    }

    /// Replaces every field of row `id` with `row`'s.
    #[inline]
    pub fn put<E: WorthEntity<Origin: worth_query_decl::Unpacked>>(
        &mut self,
        id: EntityRef<E>,
        row: E,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, E>,
        A: Writes<E>,
    {
        self.inner.put::<E>(id, row)
    }

    /// Attaches this principal's finished upload to exactly one declared
    /// blob field. Custody is spent only if this attempt publishes.
    #[inline]
    pub fn attach_blob<E: WorthEntity + WritableField<I>, F: crate::BlobSlot, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, F, I>,
        staged: crate::StagedBlobId,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, E>,
        A: WritesField<E, I>,
    {
        self.inner
            .attach_blob::<E, F, I>(id, field, staged)
            .map(drop)
    }

    /// Sets one field of row `id`.
    #[inline]
    pub fn set<E: WorthEntity + WritableField<I>, T: FieldType, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
        value: T,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, E>,
        A: WritesField<E, I>,
    {
        self.inner.set::<E, T, I>(id, field, value)
    }

    /// Writes formula `source` to formula field `field` of row `id`: refused
    /// with [`Error::Formula`] when it does not admit over the row, and
    /// otherwise evaluated in the commit, readable with
    /// [`PinnedSnapshot::evaluated`](crate::PinnedSnapshot::evaluated).
    #[inline]
    pub fn set_formula<E: WorthEntity + WritableField<I>, T: FieldType, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, FormulaField<T>, I>,
        source: &str,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, E>,
        A: WritesField<E, I>,
    {
        self.inner.set_formula::<E, T, I>(id, field, source)
    }

    /// Clears optional field `field` of row `id`: an explicit clear, which a
    /// merge keeps apart from a field never written. Only an `Option` field
    /// may be cleared.
    #[inline]
    pub fn clear<E: WorthEntity + WritableField<I>, T: FieldType, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, Option<T>, I>,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, E>,
        A: WritesField<E, I>,
    {
        self.inner.clear::<E, T, I>(id, field)
    }

    /// Adds `delta` to counter `field` of row `id`. Concurrent additions on
    /// two branches merge by summing.
    #[inline]
    pub fn add<E: WorthEntity + WritableField<I>, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, Counter, I>,
        delta: i64,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, E>,
        A: WritesField<E, I>,
    {
        self.inner.add::<E, I>(id, field, delta)
    }

    /// Moves a row and its co-disclosed children under the same identities.
    /// The writer must see the row and hold Write in both scopes.
    #[inline]
    pub fn move_scope<E: WorthEntity<Origin: worth_query_decl::Unpacked>>(
        &mut self,
        entity: EntityRef<E>,
        scope: ScopeKey,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, E>,
        A: Writes<E>,
    {
        self.inner.move_scope::<E>(entity, scope)
    }

    /// Deletes row `id`, applying every relation's delete rule.
    #[inline]
    pub fn delete<E: WorthEntity<Origin: worth_query_decl::Unpacked>>(
        &mut self,
        id: EntityRef<E>,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, E>,
        A: Writes<E>,
    {
        self.inner.delete::<E>(id)
    }

    /// Adds the `R` edge `from` → `to`. Refused for an identifiable
    /// relation, whose edges are written through their rows
    /// ([`Draft::relate_identified`]).
    #[inline]
    pub fn relate<R: UnboundRelation>(
        &mut self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<(), Error>
    where
        P: Declares<Relation, R>,
        A: Writes<R>,
    {
        self.inner.relate::<R>(from, to)
    }

    /// Removes the `R` edge `from` → `to`.
    /// Removes the `R` edge `from` → `to`. Refused for an identifiable
    /// relation, whose edges leave with their rows
    /// ([`Draft::unrelate_identified`]).
    #[inline]
    pub fn unrelate<R: UnboundRelation>(
        &mut self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<(), Error>
    where
        P: Declares<Relation, R>,
        A: Writes<R>,
    {
        self.inner.unrelate::<R>(from, to)
    }
}

impl crate::write::DraftCore<'_> {
    pub(super) fn effect_input(
        &mut self,
        field: EffectField,
        agent: PrincipalId,
        purpose: crate::PurposeId,
    ) -> Result<crate::EffectInput, Error> {
        let layout = self.core.lowered.layout(field.entity.table())?;
        let aspect = layout.aspect_of(field.index)?;
        Ok(self.tx.effect_input(field.entity, aspect, agent, purpose)?)
    }

    pub(super) fn insert<E: WorthEntity>(&mut self, row: E) -> Result<EntityRef<E>, Error> {
        self.field_stage().insert(row)
    }

    pub(super) fn insert_keyed<E: WorthEntity>(
        &mut self,
        key: &[u8],
        row: E,
    ) -> Result<EntityRef<E>, Error> {
        self.field_stage().insert_keyed(key, row)
    }

    pub(super) fn insert_witnessed<E: WorthEntity>(
        &mut self,
        key: &[u8],
        row: E,
        witnesses: &[EntityId],
    ) -> Result<EntityRef<E>, Error> {
        let placement = Placement::Witnessed(key, witnesses);
        self.field_stage().place(row, placement)
    }

    pub(super) fn insert_class_child_keyed<E: worth_query_decl::ClassChild>(
        &mut self,
        owner: EntityRef<E::Owner>,
        key: &[u8],
        slots: Vec<Option<Value>>,
    ) -> Result<EntityRef<E>, Error> {
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        let id = owner.id();
        if !matches!(layout.class, Some(crate::schema::ClassSide::Child { via, owner })
            if owner == id.table() && slots.get(via) == Some(&Some(Value::Entity(id))))
        {
            return Err(Error::unsupported(
                E::ROW_NAME,
                "the child must name its declared owner",
            ));
        }
        self.visible(id)?;
        let entity =
            self.field_stage()
                .born(layout, slots, None, Placement::KeyedChild(id, key))?;
        Ok(EntityRef::new(entity)?)
    }

    pub(super) fn place_principal<E: WorthPrincipal>(
        &mut self,
        principal: PrincipalId,
        row: E,
    ) -> Result<EntityRef<E>, Error> {
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        let tx = &mut *self.tx;
        if principal.table() != layout.table
            || !tx.principal_registered(principal)?
            || (tx.exists(principal)? && !tx.field_reader()?.visible(principal)?)
        {
            return Err(Error::NotFound(principal));
        }
        let placement = Placement::Principal(principal);
        self.field_stage().place(row, placement)
    }

    pub(super) fn insert_owned<E: WorthOwned>(
        &mut self,
        parent: EntityRef<E::Parent>,
        row: E,
    ) -> Result<EntityRef<E>, Error> {
        self.field_stage().insert_owned(parent, row)
    }

    pub(super) fn reparent<E: WorthOwned>(
        &mut self,
        id: EntityRef<E>,
        parent: EntityRef<E::Parent>,
    ) -> Result<(), Error> {
        self.visible(id.id())?;
        self.visible(parent.id())?;
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        self.core.lowered.schema.require_authored(layout.table)?;
        self.move_owned(layout, id.id(), parent.id())
    }

    fn move_owned(
        &mut self,
        layout: &EntityLayout,
        id: EntityId,
        parent: EntityId,
    ) -> Result<(), Error> {
        let old = self.field_stage().parent_of(layout, id)?;
        let (Some(owner), Some(old)) = (layout.owner, old) else {
            return Err(Error::NotFound(id));
        };
        // A parent the writer may not see answers as the row being absent,
        // never naming the parent.
        match self.visible(old) {
            Err(Error::NotFound(_)) => return Err(Error::NotFound(id)),
            seen => seen?,
        }
        if old == parent {
            // Rewriting the edge it holds changes no cell, yet the spine
            // still authorizes the write on the row and its parent, so a
            // writer refused either learns nothing from a move in place.
            self.tx.relate(owner.relation, old, id)?;
            self.log.wrote(layout.name);
            return Ok(());
        }
        let (slots, cold) = self.field_stage().stored_slots(layout, id)?;
        self.tx.unrelate(owner.relation, old, id)?;
        self.tx.relate(owner.relation, parent, id)?;
        let moved = (&slots[..], Some(parent));
        self.field_stage().store(
            (layout, id),
            ((&slots, Some(old)), &cold),
            moved,
            Written::None,
        )
    }

    pub(super) fn put<E: WorthEntity>(&mut self, id: EntityRef<E>, row: E) -> Result<(), Error> {
        self.visible(id.id())?;
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        let mut fields = self.field_stage();
        let parent = fields.parent_of(layout, id.id())?;
        let (before, cold) = fields.stored_slots(layout, id.id())?;
        let after = row.into_slots()?;
        let written = Written::All;
        fields.store(
            (layout, id.id()),
            ((&before, parent), &cold),
            (&after, parent),
            written,
        )
    }

    pub(super) fn attach_blob<E: WorthEntity, F: crate::BlobSlot, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, F, I>,
        staged: crate::StagedBlobId,
    ) -> Result<worth_value::BlobRef, Error> {
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        self.visible(id.id())?;
        let aspect = layout.aspect_of(field.index())?;
        let blob = self.tx.resolve_blob(id.id(), aspect, staged)?;
        self.field_stage().write_slot(
            layout,
            (id.id(), field.index()),
            Some(Value::blob(blob)),
            Written::Attachment(field.index(), staged),
        )?;
        Ok(blob)
    }

    pub(super) fn set<E: WorthEntity + WritableField<I>, T: FieldType, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
        value: T,
    ) -> Result<(), Error> {
        self.field_stage().set(id, field, value)
    }

    pub(super) fn set_formula<E: WorthEntity + WritableField<I>, T: FieldType, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, FormulaField<T>, I>,
        source: &str,
    ) -> Result<(), Error> {
        self.set(id, field, FormulaField::new(source))
    }

    pub(super) fn clear<E: WorthEntity + WritableField<I>, T: FieldType, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, Option<T>, I>,
    ) -> Result<(), Error> {
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        self.field_stage()
            .set_slot(layout, (id.id(), field.index()), None)
    }

    pub(super) fn add<E: WorthEntity + WritableField<I>, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, Counter, I>,
        delta: i64,
    ) -> Result<(), Error> {
        self.visible(id.id())?;
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        let aspect = layout.aspect_of(field.index())?;
        let total = match self.tx.get(id.id(), aspect)?.as_deref() {
            Some([Value::Int(total)]) => *total,
            _ => 0,
        };
        let total = total.checked_add(delta).ok_or(Error::unsupported(
            field.name(),
            "the counter would overflow i64",
        ))?;
        self.tx.put(id.id(), aspect, vec![Value::Int(total)])?;
        self.log
            .fields
            .wrote
            .insert((layout.name, Some(field.index())));
        Ok(())
    }

    pub(super) fn move_scope<E: WorthEntity>(
        &mut self,
        entity: EntityRef<E>,
        scope: ScopeKey,
    ) -> Result<(), Error> {
        self.tx.move_scope(entity.id(), scope)?;
        self.log.wrote(E::ROW_NAME);
        Ok(())
    }

    pub(super) fn delete<E: WorthEntity>(&mut self, id: EntityRef<E>) -> Result<(), Error> {
        self.field_stage().delete(id)
    }

    pub(super) fn relate<R: UnboundRelation>(
        &mut self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<(), Error> {
        self.field_stage().relate::<R>(from, to)
    }

    pub(super) fn unrelate<R: UnboundRelation>(
        &mut self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<(), Error> {
        self.field_stage().unrelate::<R>(from, to)
    }
}
