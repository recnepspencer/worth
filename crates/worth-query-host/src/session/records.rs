//! Rows outside every branch, through a session: keyed records, and home
//! and volatile entities. A home row is durable and never forks or
//! rewinds; a volatile row is observed by every reader at once and gone on
//! reopen. Either is read with `Read` and written with `Write` on the
//! session's branch itself; a key naming an entity also needs that entity
//! visible to the session. A sensitive field is withheld from a reader
//! without `ReadSensitive` there, whether it is set or not. A home write
//! is durable at once, so a speculative branch never makes one.

use std::sync::atomic::Ordering;

use worth_authz::{Ability, DisclosedField, FieldPolicy};
use worth_id::{Derivation, Domain, EntityId};
use worth_query_decl::{Declares, EntityRef, RowScope, WorthEntity, WorthRecord};
use worth_value::Value;

use super::Session;
use crate::disclose::{DisclosedEntity, Slots};
use crate::lifecycle::FrontDoorOp;
use crate::schema::{digest_u64, HomeLayout};
use crate::write::writer;
use crate::Error;

fn space(home: &HomeLayout) -> String {
    format!("worth.record.{}", home.name)
}

impl<P> Session<P> {
    /// Writes keyed record `record`, replacing the one under its key: a
    /// home record in its own durable home transaction, a volatile one by
    /// observing it.
    pub fn put_record<R: WorthRecord>(&self, record: R) -> Result<(), Error>
    where
        P: Declares<R>,
    {
        let home = self.core.lowered.home(R::NAME)?;
        let slots = record.into_slots()?;
        let key = home.key_of(&slots)?;
        self.admit_home(home, &key, Ability::Write)?;
        self.store_record(home, &home.key_bytes(&key)?, Some(home.encode(slots)?))
    }

    /// Deletes the keyed record of `R` under `key`, one value per key
    /// field in key order.
    pub fn delete_record<R: WorthRecord>(&self, key: &[Value]) -> Result<(), Error>
    where
        P: Declares<R>,
    {
        let home = self.core.lowered.home(R::NAME)?;
        self.admit_home(home, key, Ability::Write)?;
        self.store_record(home, &home.key_bytes(key)?, None)
    }

    /// The keyed record of `R` under `key`, as the session observes it.
    pub fn record<R: WorthRecord>(&self, key: &[Value]) -> Result<Option<DisclosedEntity<R>>, Error>
    where
        P: Declares<R>,
    {
        let home = self.core.lowered.home(R::NAME)?;
        let bytes = home.key_bytes(key)?;
        self.admit_home(home, key, Ability::Read)?;
        let row = match home.scope {
            RowScope::Volatile => self.core.records().observed(&space(home), &bytes)?,
            RowScope::Branch | RowScope::Home => {
                self.core.records().fields(&space(home), &bytes)?
            }
        };
        let Some(row) = row else { return Ok(None) };
        let slots = self.disclose_home(home, &row)?;
        Ok(Some(DisclosedEntity::new(
            EntityId::new(home.table, 0, 0),
            slots,
        )))
    }

    /// Observes `row` as a new volatile entity.
    pub fn observe<E: WorthEntity>(&self, row: E) -> Result<EntityRef<E>, Error>
    where
        P: Declares<E>,
    {
        let minted = self.core.volatile.fetch_add(1, Ordering::SeqCst);
        let digest = Derivation::new(Domain::VolatileEntity)
            .u64(minted)
            .fixed(&self.core.now()?.unix_micros().to_le_bytes())
            .finish();
        let slot = digest_u64(&digest);
        let id = EntityRef::new(EntityId::new(E::ENTITY.table(), slot >> 1, 0))?;
        self.observe_at(id, Some(row))?;
        Ok(id)
    }

    /// Replaces volatile entity `id` with `row`, or clears it with `None`.
    pub fn observe_at<E: WorthEntity>(&self, id: EntityRef<E>, row: Option<E>) -> Result<(), Error>
    where
        P: Declares<E>,
    {
        let home = self.core.lowered.home(E::NAME)?;
        if home.scope != RowScope::Volatile {
            return Err(Error::unsupported(
                E::NAME,
                "a home entity is written in a batch",
            ));
        }
        self.admit_home(home, &[], Ability::Write)?;
        let fields = row.map(|row| home.encode(row.into_slots()?)).transpose()?;
        self.core
            .rel
            .observe(id.id(), worth_id::SchemaAspectId::new(1), fields)?;
        Ok(())
    }

    /// Home or volatile entity `id` as the session observes it;
    /// [`Error::NotFound`] when it does not exist.
    pub fn home_row<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<DisclosedEntity<E>, Error>
    where
        P: Declares<E>,
    {
        let home = self.core.lowered.home(E::NAME)?;
        self.admit_home(home, &[], Ability::Read)?;
        let row = match home.scope {
            RowScope::Volatile => {
                (self.core.rel).observed(id.id(), worth_id::SchemaAspectId::new(1))?
            }
            RowScope::Branch | RowScope::Home => self.core.records().home_row(id.id())?,
        };
        let row = row.ok_or(Error::NotFound(id.id()))?;
        Ok(DisclosedEntity::new(
            id.id(),
            self.disclose_home(home, &row)?,
        ))
    }

    /// Refuses unless the session may use `ability` on a row of `home`
    /// under `key`; a home write never runs on a speculative branch.
    pub(crate) fn admit_home(
        &self,
        home: &HomeLayout,
        key: &[Value],
        ability: Ability,
    ) -> Result<(), Error> {
        self.core.admit(FrontDoorOp::HomeRows)?;
        let branch = self.branch()?;
        let durable = home.scope == RowScope::Home && ability == Ability::Write;
        if durable && self.core.speculative(branch)? {
            return Err(Error::SpeculativeEffect { action: home.name });
        }
        let opened = self.core.open_view(branch, self.reader(), None)?;
        // Reading is for the session's purpose, on the root the rows are
        // read from; writing is for its writer.
        match ability == Ability::Write {
            true => (self.core).require(branch, writer(self.reader()), ability)?,
            false => opened.require(ability)?,
        }
        let view = opened.view;
        for entity in key.iter().filter_map(|value| match value {
            Value::Entity(entity) => Some(*entity),
            Value::Bool(_)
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
        }) {
            if !view.exists(entity)? {
                return Err(Error::NotFound(entity));
            }
        }
        Ok(())
    }

    fn store_record(
        &self,
        home: &HomeLayout,
        key: &[u8],
        fields: Option<Vec<Value>>,
    ) -> Result<(), Error> {
        match home.scope {
            RowScope::Volatile => self.core.records().observe(&space(home), key, fields),
            RowScope::Branch | RowScope::Home => {
                (self.core.records()).edit(|records| records.put_fields(&space(home), key, fields))
            }
        }
    }

    /// `row` of `home` as the session may observe it. A home record is home
    /// metadata read by a session that may enter its branch, not a branch
    /// row: no row grant reaches it, so the rights the session holds on its
    /// branch decide each field as its policy asks. A program never stores
    /// a secret in one; were it to, only reveal would disclose it.
    fn disclose_home(&self, home: &HomeLayout, row: &[Value]) -> Result<Slots, Error> {
        let view = self
            .core
            .open_view(self.branch()?, self.reader(), None)?
            .view;
        let sensitive = view.allows_on_branch(Ability::ReadSensitive)?;
        let mut slots = Vec::with_capacity(home.fields.len());
        for (field, slot) in home.fields.iter().zip(home.decode(row)) {
            // A capability field needs read and its own ability; reading
            // sensitive fields never stands in for it.
            let disclosed = match field.shape().policy() {
                FieldPolicy::Open => true,
                FieldPolicy::Sensitive => sensitive,
                FieldPolicy::Secret => view.allows_on_branch(Ability::Reveal)?,
                FieldPolicy::Capability(gate) => {
                    view.allows_on_branch(Ability::Read)?
                        && view.allows_on_branch(Ability::Custom(gate))?
                }
            };
            slots.push(match disclosed {
                true => slot.map(DisclosedField::Value),
                false => Some(DisclosedField::Withheld),
            });
        }
        Ok(slots)
    }
}
