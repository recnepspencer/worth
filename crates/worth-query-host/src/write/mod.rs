//! Writes: typed rows written through one relational transaction, checked
//! by the program's invariants, recorded with the host's commit record and
//! committed compare-and-swap on the branch head.

mod batch;
mod keyed;
mod record;
mod rules;
mod transition;

use std::collections::BTreeSet;
use std::marker::PhantomData;

use worth_id::{BranchId, CommitId, EntityId, ScopeKey, Stamp};
use worth_query_decl::{
    Counter, EntityRef, FieldRef, FieldType, KeyChange, WorthEntity, WorthOwned, WorthRelation,
};
use worth_relational::{Birth, EntityName, NameSpec, NamingBatch, OfEntity, ReadView, Tx};

pub use batch::{Batch, Committed};
pub(crate) use keyed::run_with_key as run_keyed;
pub(crate) use record::read_record;
pub use record::CommitRecord;

use crate::home::Core;
use crate::schema::EntityLayout;
use crate::Error;

/// What one attempt of a batch wrote, for its invariants and record.
#[derive(Default)]
pub(crate) struct WriteLog {
    changes: Vec<(&'static str, KeyChange)>,
    created: BTreeSet<EntityId>,
    summary: Option<String>,
}

/// Runs `write` in `tx` as `actor` on `branch`, then the program's
/// invariants, then the commit record onto `parent`: every front-door
/// commit's body.
pub(crate) fn write_in<P, R>(
    core: &Core,
    tx: &mut Tx,
    (branch, actor, parent): (BranchId, EntityId, CommitId),
    summary: Option<&str>,
    write: impl FnOnce(&mut Write<'_, P>) -> Result<R, Error>,
) -> Result<R, Error> {
    let mut log = WriteLog::default();
    let answer = {
        let view = core.rel.view(branch, actor)?;
        write(&mut Write::new(tx, core, &view, &mut log))?
    };
    rules::check(core, tx, &log)?;
    record::write_record(core, tx, actor, parent, log.summary.as_deref().or(summary))?;
    Ok(answer)
}

/// The outcome of a relational call whose action ran host writes: the
/// host refusal the action hit, if any, wins over the spine's wrapper.
pub(crate) fn settle<T>(
    outcome: Result<T, worth_relational::Error>,
    refused: Option<Error>,
) -> Result<T, Error> {
    match refused {
        Some(error) => Err(error),
        None => Ok(outcome?),
    }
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

    /// The summary the commit record carries.
    pub fn summary(&mut self, summary: impl Into<String>) -> &mut Self {
        self.log.summary = Some(summary.into());
        self
    }

    fn visible(&mut self, entity: EntityId) -> Result<(), Error> {
        match self.log.created.contains(&entity) || self.view.exists(entity)? {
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
        for (aspect, fields) in layout.writes(slots, parent)? {
            match fields {
                Some(fields) => self.tx.put(entity, aspect, fields)?,
                None if self.tx.get(entity, aspect)?.is_some() => self.tx.remove(entity, aspect)?,
                None => {}
            }
        }
        let mut change = KeyChange::new(entity, self.scope);
        if let Some(parent) = parent {
            change = change.with_parent(parent);
        }
        self.log.changes.push((layout.name, change));
        Ok(())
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
    pub fn insert<E: WorthEntity>(&mut self, row: E) -> Result<EntityRef<E>, Error> {
        let layout = self.core.lowered.layout(E::NAME)?;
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
    ) -> Result<EntityRef<E>, Error> {
        self.visible(parent.id())?;
        let layout = self.core.lowered.layout(E::NAME)?;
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
    pub fn put<E: WorthEntity>(&mut self, id: EntityRef<E>, row: E) -> Result<(), Error> {
        self.visible(id.id())?;
        let layout = self.core.lowered.layout(E::NAME)?;
        let parent = self.parent_of(layout, id.id())?;
        self.store(layout, id.id(), &row.into_slots()?, parent)
    }

    /// Sets one field of row `id`.
    pub fn set<E: WorthEntity, T: FieldType>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T>,
        value: T,
    ) -> Result<(), Error> {
        self.set_slot::<E>(id.id(), field.index(), Some(value.to_value()?))
    }

    /// Clears optional field `field` of row `id`.
    pub fn clear<E: WorthEntity, T: FieldType>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T>,
    ) -> Result<(), Error> {
        self.set_slot::<E>(id.id(), field.index(), None)
    }

    fn set_slot<E: WorthEntity>(
        &mut self,
        entity: EntityId,
        field: usize,
        value: Option<worth_value::Value>,
    ) -> Result<(), Error> {
        self.visible(entity)?;
        let layout = self.core.lowered.layout(E::NAME)?;
        let mut slots = self.stored_slots(layout, entity)?;
        slots[field] = value;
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
        let layout = self.core.lowered.layout(E::NAME)?;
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
    ) -> Result<(), Error> {
        self.visible(id.id())?;
        let layout = self.core.lowered.layout(E::NAME)?;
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
        self.log
            .changes
            .push((E::NAME, KeyChange::new(id.id(), self.scope)));
        Ok(())
    }

    /// Deletes row `id`, applying every relation's delete rule.
    pub fn delete<E: WorthEntity>(&mut self, id: EntityRef<E>) -> Result<(), Error> {
        self.visible(id.id())?;
        let layout = self.core.lowered.layout(E::NAME)?;
        let mut change = KeyChange::new(id.id(), self.scope);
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
    ) -> Result<(), Error> {
        self.visible(from.id())?;
        self.visible(to.id())?;
        let relation = self.core.lowered.relation(R::RELATION.name())?;
        Ok(self.tx.relate(relation, from.id(), to.id())?)
    }

    pub fn unrelate<R: WorthRelation>(
        &mut self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<(), Error> {
        self.visible(from.id())?;
        let relation = self.core.lowered.relation(R::RELATION.name())?;
        Ok(self.tx.unrelate(relation, from.id(), to.id())?)
    }

    /// Commits only if row `id`'s newest stamp is still `stamp`.
    pub fn expect_stamp<E: WorthEntity>(
        &mut self,
        id: EntityRef<E>,
        stamp: Option<Stamp>,
    ) -> &mut Self {
        self.tx.expect_stamp(id.id(), stamp);
        self
    }

    /// Commits only if `field` of row `id` still holds `expected`.
    pub fn expect_field<E: WorthEntity, T: FieldType>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T>,
        expected: Option<T>,
    ) -> Result<&mut Self, Error> {
        let (aspect, position) = self.core.lowered.field_cell(E::NAME, field.index())?;
        let expected = expected.map(T::to_value).transpose()?;
        self.tx.expect_field(id.id(), aspect, position, expected);
        Ok(self)
    }

    /// Gives row `id` a persistent name of declared scheme `scheme`, born
    /// from `occurrence` (the stable bytes that identify how it arose).
    pub fn name_entity<E: WorthEntity>(
        &mut self,
        id: EntityRef<E>,
        scheme: &'static str,
        occurrence: &[u8],
    ) -> Result<(EntityName, Birth), Error> {
        self.visible(id.id())?;
        let spec = NameSpec::new(self.core.lowered.scheme(scheme)?, occurrence);
        Ok(self.tx.name_entity(id.id(), &spec)?)
    }

    /// Applies a naming batch (splits, merges, preserves and retirements),
    /// answering each operation's output names.
    pub fn rename(&mut self, batch: &NamingBatch<OfEntity>) -> Result<Vec<Vec<EntityName>>, Error> {
        Ok(self.tx.name(batch)?)
    }
}
