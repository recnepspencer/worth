//! Aspect records, home entities and keyed records written by an action.
//! An aspect record is attached to or detached from a visible row,
//! exclusive with its `one_of` group. A home entity or a durable keyed
//! record is written in the action's own commit, so it lands exactly when
//! the commit does, but it never forks or rewinds: an action on a
//! preview branch never writes one, and writing one needs `Write` on
//! the branch itself. A branch row whose field names a home entity keeps
//! it alive: deleting a home entity a branch head references refuses.

use std::collections::BTreeSet;

use worth_authz::Ability;
use worth_id::{Derivation, Domain, EntityId};
use worth_query_decl::{
    Declares, EntityRef, RowScope, WorthAspect, WorthEntity, WorthRecord, Writes,
};
use worth_value::Value;

use super::Draft;
use crate::schema::{digest_u64, HomeLayout};
use crate::Error;

impl<P, A> Draft<'_, P, A> {
    /// Attaches `record` to row `entity`, replacing the aspect it holds.
    pub fn attach<R: WorthAspect>(
        &mut self,
        entity: EntityRef<R::Of>,
        record: R,
    ) -> Result<(), Error>
    where
        P: Declares<R>,
        A: Writes<R>,
    {
        let aspect = self.core.lowered.aspect(R::ROW_NAME)?;
        let fields = (aspect.fields.iter().zip(record.into_slots()?))
            .map(|(field, slot)| {
                slot.unwrap_or_else(|| crate::schema::empty_slot(field.shape().kind()))
            })
            .collect();
        self.visible(entity.id())?;
        self.tx.put(entity.id(), aspect.aspect, fields)?;
        self.log.wrote(R::ROW_NAME);
        Ok(())
    }

    /// Detaches aspect record `R` from row `entity`; detaching an absent
    /// aspect writes nothing.
    pub fn detach<R: WorthAspect>(&mut self, entity: EntityRef<R::Of>) -> Result<(), Error>
    where
        P: Declares<R>,
        A: Writes<R>,
    {
        let aspect = self.core.lowered.aspect(R::ROW_NAME)?.aspect;
        self.visible(entity.id())?;
        if self.tx.get(entity.id(), aspect)?.is_some() {
            self.tx.remove(entity.id(), aspect)?;
            self.log.wrote(R::ROW_NAME);
        }
        Ok(())
    }

    /// Writes durable keyed record `record`, replacing the one under its
    /// key. Every entity its key names must be visible to the writer.
    pub fn put_record<R: WorthRecord>(&mut self, record: R) -> Result<(), Error>
    where
        P: Declares<R>,
        A: Writes<R>,
    {
        let home = self.home(R::ROW_NAME)?;
        let slots = record.into_slots()?;
        let key = home.key_of(&slots)?;
        self.keyed(&home, &key, Some(home.encode(slots)?))
    }

    /// Deletes the durable keyed record of `R` under `key`, one value per
    /// key field in key order.
    pub fn delete_record<R: WorthRecord>(&mut self, key: &[Value]) -> Result<(), Error>
    where
        P: Declares<R>,
        A: Writes<R>,
    {
        let home = self.home(R::ROW_NAME)?;
        self.keyed(&home, key, None)
    }

    fn keyed(
        &mut self,
        home: &HomeLayout,
        key: &[Value],
        fields: Option<Vec<Value>>,
    ) -> Result<(), Error> {
        for value in key {
            if let Value::Entity(entity) = value {
                self.visible(*entity)?;
            }
        }
        let (id, stored) = crate::home::program_record(home, &home.key_bytes(key)?, fields)?;
        match stored {
            Some(stored) => self.tx.put_record(id, stored)?,
            None if self.tx.record(id)?.is_some() => self.tx.delete_record(id)?,
            None => {}
        }
        Ok(())
    }

    /// Inserts `row` as a new home entity.
    pub fn insert_home<E: WorthEntity>(&mut self, row: E) -> Result<EntityRef<E>, Error>
    where
        P: Declares<E>,
        A: Writes<E>,
    {
        let home = self.home(E::ROW_NAME)?;
        let digest = Derivation::new(Domain::HomeEntity)
            .fixed(&self.tx.base_head().to_bytes())
            .fixed(&self.view.audience().principal().to_le_bytes())
            .fixed(&self.core.now()?.unix_micros().to_le_bytes())
            .u64(worth_id::usize_to_u64(self.log.homes))
            .finish();
        let slot = digest_u64(&digest);
        let id = EntityId::new(home.table, slot >> 1, 0);
        if self.tx.record(id)?.is_some() {
            return Err(Error::unsupported(
                E::ROW_NAME,
                "a minted home entity id is taken; run the action again",
            ));
        }
        self.tx.put_record(id, home.encode(row.into_slots()?)?)?;
        Ok(EntityRef::new(id)?)
    }

    /// Replaces every field of home entity `id` with `row`'s.
    pub fn put_home<E: WorthEntity>(&mut self, id: EntityRef<E>, row: E) -> Result<(), Error>
    where
        P: Declares<E>,
        A: Writes<E>,
    {
        let home = self.home(E::ROW_NAME)?;
        self.tx.record(id.id())?.ok_or(Error::NotFound(id.id()))?;
        Ok(self
            .tx
            .put_record(id.id(), home.encode(row.into_slots()?)?)?)
    }

    /// Deletes home entity `id`; refused while any branch head references
    /// it.
    pub fn delete_home<E: WorthEntity>(&mut self, id: EntityRef<E>) -> Result<(), Error>
    where
        P: Declares<E>,
        A: Writes<E>,
    {
        self.home(E::ROW_NAME)?;
        self.tx.record(id.id())?.ok_or(Error::NotFound(id.id()))?;
        Ok(self.tx.delete_record(id.id())?)
    }

    /// The layout of durable home row `name`, once this action may write
    /// it; the write is logged so the action's declaration confines it.
    fn home(&mut self, name: &'static str) -> Result<HomeLayout, Error> {
        let home = self.core.lowered.home(name)?.clone();
        if home.scope != RowScope::Home {
            return Err(Error::unsupported(
                name,
                "a volatile row is observed through the session, never written by an action",
            ));
        }
        if self.core.speculative(self.view.branch())? {
            return Err(Error::SpeculativeEffect { action: name });
        }
        self.core.require_live(self.view.branch())?;
        self.view.require_on_branch(Ability::Write)?;
        self.log.wrote(name);
        self.log.homes += 1;
        Ok(home)
    }
}

pub(super) struct HomeReferences {
    before: BTreeSet<EntityId>,
    after: BTreeSet<EntityId>,
}

impl<P, A> super::EditStage<'_, P, A> {
    /// Check every new target before taking even the first reference.
    /// The reads stay in the attempt if the action catches a refusal.
    pub(super) fn prepare_references(
        &mut self,
        before: &[Option<Value>],
        after: &[Option<Value>],
    ) -> Result<HomeReferences, Error> {
        let lowered = &self.core.lowered;
        let homes = |row: &[Option<Value>]| -> BTreeSet<EntityId> {
            row.iter()
                .flatten()
                .filter_map(|value| match value {
                    Value::Entity(target) if lowered.is_home_entity(target.table()) => {
                        Some(*target)
                    }
                    Value::Entity(_)
                    | Value::Bool(_)
                    | Value::Int(_)
                    | Value::UInt(_)
                    | Value::Float(_)
                    | Value::Decimal(_)
                    | Value::BigInt(_)
                    | Value::Text(_)
                    | Value::Bytes(_)
                    | Value::Date(_)
                    | Value::Timestamp(_)
                    | Value::Name(_)
                    | Value::Blob(_)
                    | Value::Secret(_)
                    | Value::Stamp(_) => None,
                })
                .collect()
        };
        let (before, after) = (homes(before), homes(after));
        for target in after.difference(&before) {
            self.tx.require_record(*target)?;
        }
        Ok(HomeReferences { before, after })
    }

    pub(super) fn reference_homes(
        &mut self,
        entity: EntityId,
        HomeReferences { before, after }: HomeReferences,
    ) -> Result<(), Error> {
        for target in after.difference(&before) {
            self.tx.reference_record(entity, *target)?;
        }
        for target in before.difference(&after) {
            self.tx.unreference_record(entity, *target)?;
        }
        Ok(())
    }
}
