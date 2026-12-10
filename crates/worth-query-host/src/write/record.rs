//! Records and home entities written in a batch. An aspect record is
//! attached to or detached from a visible row, exclusive with its `one_of`
//! group. A home entity is written in the batch's own commit, so it lands
//! exactly when the batch does, but it never forks or rewinds: a batch on a
//! speculative branch never writes one, and writing one needs `Write` on
//! the branch itself. A branch row whose field names a home entity keeps it
//! alive: deleting a home entity a branch head references refuses.

use std::collections::BTreeSet;

use worth_authz::Ability;
use worth_id::{Derivation, Domain, EntityId};
use worth_query_decl::{Declares, EntityRef, KeyChange, RowScope, WorthAspect, WorthEntity};
use worth_value::Value;

use super::Write;
use crate::schema::{digest_u64, HomeLayout};
use crate::Error;

impl<P> Write<'_, P> {
    /// Attaches `record` to row `entity`, replacing the aspect it holds.
    pub fn attach<R: WorthAspect>(
        &mut self,
        entity: EntityRef<R::Of>,
        record: R,
    ) -> Result<(), Error>
    where
        P: Declares<R>,
    {
        let aspect = self.core.lowered.aspect(R::NAME)?;
        let fields = (aspect.fields.iter().zip(record.into_slots()?))
            .map(|(field, slot)| {
                slot.unwrap_or_else(|| crate::schema::empty_slot(field.shape().kind()))
            })
            .collect();
        self.visible(entity.id())?;
        self.tx.put(entity.id(), aspect.aspect, fields)?;
        self.note::<R::Of>(entity.id())
    }

    /// Detaches aspect record `R` from row `entity`; detaching an absent
    /// aspect writes nothing.
    pub fn detach<R: WorthAspect>(&mut self, entity: EntityRef<R::Of>) -> Result<(), Error>
    where
        P: Declares<R>,
    {
        let aspect = self.core.lowered.aspect(R::NAME)?.aspect;
        self.visible(entity.id())?;
        if self.tx.get(entity.id(), aspect)?.is_some() {
            self.tx.remove(entity.id(), aspect)?;
            self.note::<R::Of>(entity.id())?;
        }
        Ok(())
    }

    fn note<E: WorthEntity>(&mut self, entity: EntityId) -> Result<(), Error> {
        let scope = self.scope_of(entity)?;
        self.log
            .changes
            .push((E::NAME, KeyChange::new(entity, scope)));
        Ok(())
    }

    /// Inserts `row` as a new home entity.
    pub fn insert_home<E: WorthEntity>(&mut self, row: E) -> Result<EntityRef<E>, Error>
    where
        P: Declares<E>,
    {
        let home = self.home::<E>()?;
        let digest = Derivation::new(Domain::HomeEntity)
            .fixed(&self.tx.base_head().to_bytes())
            .fixed(&self.view.audience().principal().to_le_bytes())
            .fixed(&self.core.now()?.unix_micros().to_le_bytes())
            .u64(worth_id::usize_to_u64(self.log.homes.len()))
            .finish();
        let slot = digest_u64(&digest);
        let id = EntityId::new(home.table, slot >> 1, 0);
        if self.tx.record(id)?.is_some() {
            return Err(Error::unsupported(
                E::NAME,
                "a minted home entity id is taken; retry the batch",
            ));
        }
        self.tx.put_record(id, home.encode(row.into_slots()?)?)?;
        Ok(EntityRef::new(id)?)
    }

    /// Replaces every field of home entity `id` with `row`'s.
    pub fn put_home<E: WorthEntity>(&mut self, id: EntityRef<E>, row: E) -> Result<(), Error>
    where
        P: Declares<E>,
    {
        let home = self.home::<E>()?;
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
    {
        self.home::<E>()?;
        self.tx.record(id.id())?.ok_or(Error::NotFound(id.id()))?;
        Ok(self.tx.delete_record(id.id())?)
    }

    /// The layout of home entity `E`, once this batch may write it; the
    /// write is logged so a declared action confines it.
    fn home<E: WorthEntity>(&mut self) -> Result<HomeLayout, Error> {
        let home = self.core.lowered.home(E::NAME)?.clone();
        if home.scope != RowScope::Home {
            return Err(Error::unsupported(
                E::NAME,
                "a volatile entity is observed, not written in a batch",
            ));
        }
        if self.core.speculative(self.view.branch())? {
            return Err(Error::SpeculativeEffect { action: E::NAME });
        }
        if !self.view.allows_on_branch(Ability::Write)? {
            return Err(worth_authz::Error::MissingRight {
                principal: self.view.audience().principal(),
                ability: Ability::Write,
                target: worth_authz::GrantTarget::Branch(self.view.branch()),
            }
            .into());
        }
        self.log.homes.push(E::NAME);
        Ok(home)
    }

    /// Moves the references branch row `entity` holds to home entities
    /// from those in `before` to those in `after`.
    pub(super) fn reference_homes(
        &mut self,
        entity: EntityId,
        before: &[Value],
        after: &[Value],
    ) -> Result<(), Error> {
        let lowered = &self.core.lowered;
        let homes = |row: &[Value]| -> BTreeSet<EntityId> {
            (row.iter())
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
            self.tx.reference_record(entity, *target)?;
        }
        for target in before.difference(&after) {
            self.tx.unreference_record(entity, *target)?;
        }
        Ok(())
    }
}
