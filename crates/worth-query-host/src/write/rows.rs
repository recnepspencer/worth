//! Typed row writes: inserts, replacements, single fields, counters,
//! deletions and relation edges, each one the action declares.

use worth_id::{EntityId, ScopeKey};
use worth_query_decl::{
    lowering::UnboundRelation, lowering::WritableField, lowering::WritesField, Counter, Declares,
    Entity, EntityRef, FieldRef, FieldType, FormulaField, Relation, WorthEntity, WorthOwned,
    WorthPrincipal, Writes,
};
use worth_value::Value;

use super::{draft::Placement, Draft};
use crate::schema::{EntityLayout, Written};
use crate::Error;

/// A typed source slot, without a caller-supplied digest or storage key.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EffectField {
    entity: EntityId,
    index: usize,
}

impl EffectField {
    pub fn new<E: WorthEntity, F: worth_query_decl::lowering::BlobSlot, const I: u16>(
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
        agent: EntityId,
        purpose: worth_query_decl::PurposeId,
    ) -> Result<crate::EffectInput, Error> {
        self.inner.effect_input(field, agent, purpose)
    }
}

impl<P, A> Draft<'_, P, A> {
    /// Inserts `row` as a new entity.
    #[inline]
    pub fn insert<E: WorthEntity<Origin: worth_query_decl::__macro::Unpacked>>(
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
    pub fn insert_keyed<E: WorthEntity<Origin: worth_query_decl::__macro::Unpacked>>(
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
    pub fn insert_witnessed<E: WorthEntity<Origin: worth_query_decl::__macro::Unpacked>>(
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
        E: worth_query_decl::lowering::ClassChild<Origin: worth_query_decl::__macro::Unpacked>,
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

    /// Clears the payload of `owner`'s part at `key`, keeping the row. The
    /// permit's holder decides that the answer is retired first.
    #[doc(hidden)]
    pub fn release_output_part<C, T>(
        &mut self,
        grant: &crate::PlatformRecordGrant<P>,
        owner: EntityRef<C::Owner>,
        key: C::Key,
    ) -> Result<(), Error>
    where
        C: worth_query_decl::FamilyPart<
            Permit = worth_query_decl::lowering::JobAnswered,
            Slot = Option<worth_query_decl::BlobField<T>>,
            Payload = T,
        >,
        T: FieldType + worth_query_decl::WorthBinaryValue,
        P: Declares<Entity, C>,
        A: Writes<C>,
    {
        grant.require::<worth_query_decl::JobRun>(self.inner.core)?;
        let layout = self.inner.core.lowered.layout(C::ENTITY.table())?;
        let key = worth_query_decl::PartKey::coordinate(key).to_le_bytes();
        let id = worth_relational::part_row(layout.table, owner.id(), &key);
        self.inner
            .field_stage()
            .set_slot(layout, (id, C::PAYLOAD.index()), None)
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
        principal: EntityId,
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
    pub fn put<E: WorthEntity<Origin: worth_query_decl::__macro::Unpacked>>(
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
    pub fn attach_blob<
        E: WorthEntity + WritableField<I>,
        F: worth_query_decl::lowering::BlobSlot,
        const I: u16,
    >(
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
    pub fn move_scope<E: WorthEntity<Origin: worth_query_decl::__macro::Unpacked>>(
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
    pub fn delete<E: WorthEntity<Origin: worth_query_decl::__macro::Unpacked>>(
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

mod operations;
