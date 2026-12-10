//! Writes: typed rows written through one relational transaction; the
//! spine decides the program's invariants as it seals the commit, and each
//! landed commit carries its own account.

mod account;
mod action;
mod batch;
mod effect;
mod keyed;
mod preconditions;
mod record;
mod transition;

use std::collections::BTreeSet;
use std::marker::PhantomData;

use worth_id::{EntityId, ScopeKey};
use worth_query_decl::{
    Counter, Declares, EntityRef, FieldRef, FieldType, KeyChange, WorthEntity, WorthOwned,
    WorthRelation,
};
use worth_relational::{ReadView, Reader, Tx};

pub(crate) use account::{note, settle_movement};
pub use action::action_intent;
pub(crate) use action::{confine, ActionRun};
pub use batch::{Batch, Committed};
pub(crate) use effect::action_id;
pub(crate) use keyed::{run_with_key as run_keyed, KeyedCall};
pub use keyed::{KeyedRunOutcome, RunKey};

/// Whom a write by `actor` is authorized for: its principal, bound to no
/// purpose. A purpose narrows what a session reads, never what it may
/// write: an allow grant bound to a purpose opens no write, and a deny
/// binds every write alike.
pub(crate) fn writer(actor: Reader) -> Reader {
    Reader::new(actor.principal())
}

use crate::home::Core;
use crate::schema::EntityLayout;
use crate::Error;

/// What one attempt of a batch wrote, for its invariants and record.
#[derive(Default)]
pub(crate) struct WriteLog {
    changes: Vec<(&'static str, KeyChange)>,
    created: BTreeSet<EntityId>,
    /// The home entity each home write of the attempt wrote, in order.
    homes: Vec<&'static str>,
    summary: Option<String>,
    /// Whether the attempt runs an action declaring an external effect.
    effects_admitted: bool,
    /// How many effects the attempt sent.
    effects: u64,
}

/// Runs `write` in `tx`: every front-door commit's body. The spine decides
/// the program's invariants when the commit seals. Answers the summary the
/// writes gave their commit.
pub(crate) fn write_in<P, R>(
    core: &Core,
    tx: &mut Tx,
    write: impl FnOnce(&mut Write<'_, P>) -> Result<R, Error>,
) -> Result<(R, Option<String>), Error> {
    let mut log = WriteLog::default();
    let answer = {
        // Visibility is judged at the head the transaction writes onto,
        // on the very root it began on: the write door opens no second
        // snapshot a commit landing in between could move.
        let view = tx.view()?;
        write(&mut Write::new(tx, core, &view, &mut log))?
    };
    Ok((answer, log.summary))
}

/// One attempt of a batch: typed writes as one principal. Every row the
/// writer names must be visible to it; an invisible row and an absent row
/// refuse alike ([`Error::NotFound`]).
pub struct Write<'a, P> {
    tx: &'a mut Tx,
    core: &'a Core,
    view: &'a ReadView,
    scope: ScopeKey,
    log: &'a mut WriteLog,
    program: PhantomData<fn() -> P>,
}

impl<'a, P> Write<'a, P> {
    pub(crate) fn new(
        tx: &'a mut Tx,
        core: &'a Core,
        view: &'a ReadView,
        log: &'a mut WriteLog,
    ) -> Self {
        Self {
            tx,
            core,
            view,
            scope: ScopeKey::new(0),
            log,
            program: PhantomData,
        }
    }

    /// The disclosure scope rows inserted from now on belong to.
    pub fn in_scope(&mut self, scope: ScopeKey) -> &mut Self {
        self.scope = scope;
        self
    }

    /// The summary the commit's account carries.
    pub fn summary(&mut self, summary: impl Into<String>) -> &mut Self {
        self.log.summary = Some(summary.into());
        self
    }

    /// Refuses `entity` unless this attempt created it or the writer may
    /// see it on the head the transaction began on; the check joins the
    /// transaction's read set, so the commit rebases onto a moved head
    /// only while the row stays visible there.
    fn visible(&mut self, entity: EntityId) -> Result<(), Error> {
        match self.log.created.contains(&entity) || self.tx.visible(entity)? {
            true => Ok(()),
            false => Err(Error::NotFound(entity)),
        }
    }

    fn store(
        &mut self,
        layout: &EntityLayout,
        entity: EntityId,
        slots: &[Option<worth_value::Value>],
        parent: Option<EntityId>,
    ) -> Result<(), Error> {
        let before = self.tx.get(entity, layout.row)?.unwrap_or_default();
        let after: Vec<_> = slots.iter().flatten().cloned().collect();
        self.reference_homes(entity, &before, &after)?;
        for (aspect, fields) in layout.writes(slots, parent)? {
            match fields {
                Some(fields) => self.tx.put(entity, aspect, fields)?,
                None if self.tx.get(entity, aspect)?.is_some() => self.tx.remove(entity, aspect)?,
                None => {}
            }
        }
        let scope = self.scope_of(entity)?;
        let mut change = KeyChange::new(entity, scope);
        if let Some(parent) = parent {
            change = change.with_parent(parent);
        }
        self.log.changes.push((layout.name, change));
        Ok(())
    }

    /// The disclosure scope `entity` is placed in.
    fn scope_of(&mut self, entity: EntityId) -> Result<ScopeKey, Error> {
        self.tx.scope_of(entity)?.ok_or(Error::NotFound(entity))
    }

    fn create(
        &mut self,
        layout: &EntityLayout,
        slots: Vec<Option<worth_value::Value>>,
        parent: Option<EntityId>,
    ) -> Result<EntityId, Error> {
        let entity = self.tx.create(layout.table, 0, self.scope)?;
        self.log.created.insert(entity);
        self.store(layout, entity, &slots, parent)?;
        Ok(entity)
    }

    /// Inserts `row` as a new entity.
    pub fn insert<E: WorthEntity>(&mut self, row: E) -> Result<EntityRef<E>, Error>
    where
        P: Declares<E>,
    {
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        if layout.owner.is_some() {
            return Err(Error::unsupported(
                E::NAME,
                "an owned row is inserted with insert_owned under its parent",
            ));
        }
        let entity = self.create(layout, row.into_slots()?, None)?;
        Ok(EntityRef::new(entity)?)
    }

    /// Inserts `row` owned by `parent`: deleting the parent deletes it, and
    /// its owned key is unique under the parent.
    pub fn insert_owned<E: WorthOwned>(
        &mut self,
        parent: EntityRef<E::Parent>,
        row: E,
    ) -> Result<EntityRef<E>, Error>
    where
        P: Declares<E>,
    {
        self.visible(parent.id())?;
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        let owner = layout
            .owner
            .ok_or(Error::unsupported(E::NAME, "the entity declares no owner"))?;
        let entity = self.create(layout, row.into_slots()?, Some(parent.id()))?;
        self.tx.relate(owner.relation, parent.id(), entity)?;
        Ok(EntityRef::new(entity)?)
    }

    fn parent_of(
        &mut self,
        layout: &EntityLayout,
        entity: EntityId,
    ) -> Result<Option<EntityId>, Error> {
        let Some(owner) = layout.owner else {
            return Ok(None);
        };
        Ok(match self.tx.get(entity, owner.aspect)?.as_deref() {
            Some([worth_value::Value::Entity(parent)]) => Some(*parent),
            _ => None,
        })
    }

    /// Replaces every field of row `id` with `row`'s.
    pub fn put<E: WorthEntity>(&mut self, id: EntityRef<E>, row: E) -> Result<(), Error>
    where
        P: Declares<E>,
    {
        self.visible(id.id())?;
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        let parent = self.parent_of(layout, id.id())?;
        self.store(layout, id.id(), &row.into_slots()?, parent)
    }

    /// Sets one field of row `id`.
    pub fn set<E: WorthEntity, T: FieldType>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T>,
        value: T,
    ) -> Result<(), Error>
    where
        P: Declares<E>,
    {
        self.set_slot::<E>(id.id(), field.index(), Some(value.to_value()?))
    }

    /// Clears optional field `field` of row `id`.
    pub fn clear<E: WorthEntity, T: FieldType>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T>,
    ) -> Result<(), Error>
    where
        P: Declares<E>,
    {
        self.set_slot::<E>(id.id(), field.index(), None)
    }

    fn set_slot<E: WorthEntity>(
        &mut self,
        entity: EntityId,
        field: usize,
        value: Option<worth_value::Value>,
    ) -> Result<(), Error> {
        self.visible(entity)?;
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        let mut slots = self.stored_slots(layout, entity)?;
        let Some(slot) = slots.get_mut(field) else {
            return Err(Error::unsupported(
                E::NAME,
                "a row has one slot per declared field",
            ));
        };
        *slot = value;
        let parent = self.parent_of(layout, entity)?;
        self.store(layout, entity, &slots, parent)
    }

    pub(crate) fn put_slot<E: WorthEntity>(
        &mut self,
        entity: EntityId,
        field: usize,
        value: worth_value::Value,
    ) -> Result<(), Error> {
        self.set_slot::<E>(entity, field, Some(value))
    }

    pub(crate) fn stored_slot<E: WorthEntity>(
        &mut self,
        entity: EntityId,
        field: usize,
    ) -> Result<Option<worth_value::Value>, Error> {
        self.visible(entity)?;
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        Ok(self.stored_slots(layout, entity)?.swap_remove(field))
    }

    pub(crate) fn stored_slots(
        &mut self,
        layout: &EntityLayout,
        entity: EntityId,
    ) -> Result<Vec<Option<worth_value::Value>>, Error> {
        let row = self.tx.get(entity, layout.row)?.unwrap_or_default();
        let tx = &mut *self.tx;
        layout.slots(&row, |aspect| {
            Ok(tx.get(entity, aspect)?.and_then(|mut total| total.pop()))
        })
    }

    /// Adds `delta` to counter `field` of row `id`. Concurrent additions on
    /// two branches merge by summing.
    pub fn add<E: WorthEntity>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, Counter>,
        delta: i64,
    ) -> Result<(), Error>
    where
        P: Declares<E>,
    {
        self.visible(id.id())?;
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        let aspect = layout
            .side_of(field.index())
            .ok_or(Error::Undeclared { name: field.name() })?;
        let total = match self.tx.get(id.id(), aspect)?.as_deref() {
            Some([worth_value::Value::Int(total)]) => *total,
            _ => 0,
        };
        let total = total.checked_add(delta).ok_or(Error::unsupported(
            field.name(),
            "the counter would overflow i64",
        ))?;
        self.tx
            .put(id.id(), aspect, vec![worth_value::Value::Int(total)])?;
        let scope = self.scope_of(id.id())?;
        self.log
            .changes
            .push((E::NAME, KeyChange::new(id.id(), scope)));
        Ok(())
    }

    /// Deletes row `id`, applying every relation's delete rule.
    pub fn delete<E: WorthEntity>(&mut self, id: EntityRef<E>) -> Result<(), Error>
    where
        P: Declares<E>,
    {
        self.visible(id.id())?;
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        let mut change = KeyChange::new(id.id(), self.scope_of(id.id())?);
        if let Some(parent) = self.parent_of(layout, id.id())? {
            change = change.with_parent(parent);
        }
        self.tx.delete(id.id())?;
        self.log.changes.push((E::NAME, change));
        Ok(())
    }

    pub fn relate<R: WorthRelation>(
        &mut self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<(), Error>
    where
        P: Declares<R>,
    {
        self.visible(from.id())?;
        self.visible(to.id())?;
        let relation = self.core.lowered.relation(R::RELATION.name())?;
        Ok(self.tx.relate(relation, from.id(), to.id())?)
    }

    pub fn unrelate<R: WorthRelation>(
        &mut self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<(), Error>
    where
        P: Declares<R>,
    {
        self.visible(from.id())?;
        self.visible(to.id())?;
        let relation = self.core.lowered.relation(R::RELATION.name())?;
        Ok(self.tx.unrelate(relation, from.id(), to.id())?)
    }
}
