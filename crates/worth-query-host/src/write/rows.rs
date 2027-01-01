//! Typed row writes: inserts, replacements, single fields, counters,
//! deletions and relation edges, each one the action declares.

use worth_id::{EntityId, ScopeKey};
use worth_query_decl::lowering::{
    Declares, Entity, FamilyPart, FieldRef, FieldType, InsertRow, ProgramScope, Relation,
    UnboundRelation, WorthEntity, WorthKey, WorthOwned, WorthPrincipal, WritableField, Writes,
    WritesField,
};
use worth_query_decl::{Counter, EntityRef};
use worth_value::Value;

use super::{draft::Placement, Draft};
use crate::Error;
use worth_query_settle::{EntityLayout, Written};

use worth_query_runtime::EffectField;

impl<P: worth_query_decl::WorthProgram, A> Draft<'_, P, A> {
    /// Resolve a governed attachment in this attempt for a typed effect.
    #[inline]
    pub(crate) fn effect_input_inner(
        &mut self,
        field: EffectField,
        agent: EntityId,
        purpose: worth_query_decl::PurposeId,
    ) -> Result<worth_relational::EffectInput, Error> {
        self.inner.effect_input(field, agent, purpose)
    }
}

impl<P: ProgramScope, A> Draft<'_, P, A> {
    /// Inserts `row` as a new entity (branch entity or home entity).
    #[inline]
    pub fn insert<R: InsertRow<Entity: WorthEntity<Origin: worth_query_decl::__macro::Unpacked>>>(
        &mut self,
        row: R,
    ) -> Result<EntityRef<R::Entity>, Error>
    where
        P: Declares<Entity, R::Entity>,
        A: Writes<R::Entity>,
    {
        let row = row.into_row(self.inner.principal())?;
        if self
            .inner
            .core
            .lowered
            .home(<R::Entity as worth_query_decl::lowering::WorthRow>::ROW_NAME)
            .is_ok()
        {
            return self.inner.insert_home::<R::Entity>(row);
        }
        self.inner.field_stage().insert::<R::Entity>(row)
    }

    /// Inserts `row` as the entity typed `key` names in the draft's scope
    /// ([`EditStage::insert_keyed`](super::EditStage::insert_keyed)).
    #[inline]
    pub fn insert_keyed<
        R: InsertRow<Entity: WorthEntity<Origin: worth_query_decl::__macro::Unpacked>>,
    >(
        &mut self,
        key: &<R::Entity as WorthEntity>::Key,
        row: R,
    ) -> Result<EntityRef<R::Entity>, Error>
    where
        P: Declares<Entity, R::Entity>,
        A: Writes<R::Entity>,
        <R::Entity as WorthEntity>::Key: WorthKey,
    {
        let row = row.into_row(self.inner.principal())?;
        self.inner.field_stage().insert_keyed::<R::Entity>(key, row)
    }

    #[inline]
    pub(crate) fn insert_witnessed_inner<
        E: WorthEntity<Origin: worth_query_decl::__macro::Unpacked>,
    >(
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

    /// Inserts a child under a typed semantic key local to this owner occurrence.
    #[inline]
    pub fn insert_child<
        E: worth_query_decl::lowering::ClassChild<Origin: worth_query_decl::__macro::Unpacked>,
    >(
        &mut self,
        owner: EntityRef<E::Owner>,
        key: &E::Key,
        row: E,
    ) -> Result<EntityRef<E>, Error>
    where
        P: Declares<Entity, E>,
        A: Writes<E>,
        E::Key: WorthKey,
    {
        let encoded = WorthKey::encode_key(key)?;
        self.inner
            .insert_child::<E>(owner, encoded.as_bytes(), row.into_slots()?)
    }

    /// Clears the payload of `owner`'s part at `key`, keeping the row. The
    /// permit's holder decides that the answer is retired first.
    #[doc(hidden)]
    pub(crate) fn release_output_part_inner<C, T>(
        &mut self,
        grant: &worth_query_runtime::PlatformRecordGrant<P>,
        owner: EntityRef<C::Owner>,
        key: <C as FamilyPart>::Key,
    ) -> Result<(), Error>
    where
        C: FamilyPart<
            Permit = worth_query_decl::lowering::JobAnswered,
            Slot = Option<worth_query_decl::BlobField<T>>,
            Payload = T,
        >,
        T: FieldType + worth_query_decl::WorthBinaryValue,
        P: Declares<Entity, C>,
        A: Writes<C>,
    {
        grant.require::<worth_query_decl::lowering::JobRun>(self.inner.core)?;
        let layout = self.inner.core.lowered.layout(C::ENTITY.table())?;
        let key = worth_query_decl::lowering::PartKey::coordinate(key).to_le_bytes();
        let id = worth_relational::part_row(layout.table(), owner.id(), &key);
        self.inner
            .field_stage()
            .set_slot(layout, (id, C::PAYLOAD.index()), None)
    }

    #[inline]
    pub(crate) fn place_principal_inner<E: WorthPrincipal>(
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
    pub fn insert_owned<R: InsertRow<Entity: WorthOwned>>(
        &mut self,
        parent: EntityRef<<R::Entity as WorthOwned>::Parent>,
        row: R,
    ) -> Result<EntityRef<R::Entity>, Error>
    where
        P: Declares<Entity, R::Entity>,
        A: Writes<R::Entity>,
    {
        let row = row.into_row(self.inner.principal())?;
        self.inner
            .field_stage()
            .insert_owned::<R::Entity>(parent, row)
    }

    /// Moves owned row `id` under `parent` in one write: its owner edge
    /// leaves the old parent for the new one, and its owned key and every
    /// field move with it (refused when the key is taken under `parent`).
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

    /// Attaches this principal's finished upload to exactly one declared
    /// blob field. Custody is spent only if this attempt publishes.
    #[inline]
    pub fn attach_blob<
        E: WorthEntity + WritableField<I, A>,
        F: worth_query_decl::lowering::BlobSlot,
        I,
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

    /// Sets one field of row `id`. Pass `None` to clear an optional field.
    #[inline]
    pub fn set<E: WorthEntity, T: FieldType>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T, impl Settable<E, A>>,
        value: T,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, E>,
    {
        Settable::assign(self, id, field, value)
    }

    /// Adds `delta` to counter `field` of row `id`. Concurrent additions on
    /// two branches merge by summing.
    #[inline]
    pub fn add<E: WorthEntity + WritableField<I, A>, I>(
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

    /// Deletes row `id`, applying every relation's delete rule (or ref-count check for home entities).
    #[inline]
    pub fn delete<E: WorthEntity<Origin: worth_query_decl::__macro::Unpacked>>(
        &mut self,
        id: EntityRef<E>,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, E>,
        A: Writes<E>,
    {
        if self.inner.core.lowered.home(E::ROW_NAME).is_ok() {
            return self.inner.delete_home::<E>(id);
        }
        self.inner.field_stage().delete::<E>(id)
    }

    /// Adds the `R` edge `from` → `to`. Refused for an identifiable
    /// relation, whose edges are written through their rows
    /// (`OpsDraftAdvancedExt::relate_identified`).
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
        self.inner.field_stage().relate::<R>(from, to)
    }

    /// Removes the `R` edge `from` → `to`. Refused for an identifiable
    /// relation, whose edges leave with their rows
    /// (`OpsDraftAdvancedExt::unrelate_identified`).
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
        self.inner.field_stage().unrelate::<R>(from, to)
    }
}

mod mutation;

/// Check the marker on the supplied handle after argument inference.
/// Binding the marker directly can infer the only allowed field instead.
// v2-guard: law-trait
pub trait Settable<E: WorthEntity, A>: Sized {
    fn assign<P: ProgramScope + Declares<Entity, E>, T: FieldType>(
        draft: &mut Draft<'_, P, A>,
        id: EntityRef<E>,
        field: FieldRef<E, T, Self>,
        value: T,
    ) -> Result<(), Error>;
}
impl<E, A, I> Settable<E, A> for I
where
    A: WritesField<E, I>,
    E: WorthEntity + WritableField<I, A>,
{
    fn assign<P: ProgramScope + Declares<Entity, E>, T: FieldType>(
        draft: &mut Draft<'_, P, A>,
        id: EntityRef<E>,
        field: FieldRef<E, T, Self>,
        value: T,
    ) -> Result<(), Error> {
        if draft.inner.core.lowered.home(E::ROW_NAME).is_ok() {
            return draft.inner.set_home(id, field, value);
        }
        draft.inner.field_stage().set(id, field, value)
    }
}
