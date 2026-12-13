//! Rows outside every branch, through a session: keyed records, and home
//! and volatile entities, read here and written by an action, or, when
//! volatile, observed here. A home row is durable and never forks or
//! rewinds; a volatile row is observed by every reader at once and gone on
//! reopen. Either is read with `Read` and written with `Write` on the
//! session's branch itself; a key naming an entity also needs that entity
//! visible to the session. A sensitive field is withheld from a reader
//! without `ReadSensitive` there, whether it is set or not. A home write
//! is durable at once, so a speculative branch never makes one.

use std::sync::atomic::Ordering;

use worth_authz::{Ability, RowShape};
use worth_id::{Derivation, Domain, EntityId};
use worth_query_decl::{Declares, EntityRef, RowScope, WorthEntity, WorthRecord};
use worth_value::Value;

use super::Session;
use crate::disclose::{DisclosedEntity, Slots};
use crate::home::program_space;
use crate::lifecycle::FrontDoorOp;
use crate::schema::{digest_u64, HomeLayout};
use crate::write::writer;
use crate::Error;

impl<P> Session<P> {
    /// Observes volatile keyed record `record`, replacing the one under
    /// its key: shared with every reader at once, never committed and
    /// gone on reopen. A durable record is written by an action
    /// ([`Draft::put_record`](crate::Draft::put_record)).
    pub fn observe_record<R: WorthRecord>(&self, record: R) -> Result<(), Error>
    where
        P: Declares<R>,
    {
        let home = self.volatile(R::ROW_NAME)?;
        let slots = record.into_slots()?;
        let key = home.key_of(&slots)?;
        self.admit_home(&key, Ability::Write)?;
        let fields = Some(home.encode(slots)?);
        (self.core.records()).observe(&program_space(home), &home.key_bytes(&key)?, fields)
    }

    /// Clears the volatile keyed record of `R` under `key`, one value per
    /// key field in key order.
    pub fn clear_record<R: WorthRecord>(&self, key: &[Value]) -> Result<(), Error>
    where
        P: Declares<R>,
    {
        let home = self.volatile(R::ROW_NAME)?;
        self.admit_home(key, Ability::Write)?;
        (self.core.records()).observe(&program_space(home), &home.key_bytes(key)?, None)
    }

    /// The layout of volatile row `name`; a durable one refuses.
    fn volatile(&self, name: &'static str) -> Result<&HomeLayout, Error> {
        let home = self.core.lowered.home(name)?;
        match home.scope {
            RowScope::Volatile => Ok(home),
            RowScope::Branch | RowScope::Home => Err(Error::unsupported(
                name,
                "a durable row is written by an action, never observed",
            )),
        }
    }

    /// The keyed record of `R` under `key`, as the session observes it.
    pub fn record<R: WorthRecord>(&self, key: &[Value]) -> Result<Option<DisclosedEntity<R>>, Error>
    where
        P: Declares<R>,
    {
        let home = self.core.lowered.home(R::ROW_NAME)?;
        let bytes = home.key_bytes(key)?;
        let opened = self.admit_home(key, Ability::Read)?;
        let row = match home.scope {
            RowScope::Volatile => self.core.records().observed(&program_space(home), &bytes)?,
            RowScope::Branch | RowScope::Home => {
                self.core.records().fields(&program_space(home), &bytes)?
            }
        };
        let Some(row) = row else {
            self.release_home(&opened)?;
            return Ok(None);
        };
        let slots = self.disclose_home(&opened, home, &row)?;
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
        let home = self.volatile(E::ROW_NAME)?;
        self.admit_home(&[], Ability::Write)?;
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
        let home = self.core.lowered.home(E::ROW_NAME)?;
        let opened = self.admit_home(&[], Ability::Read)?;
        let row = match home.scope {
            RowScope::Volatile => {
                (self.core.rel).observed(id.id(), worth_id::SchemaAspectId::new(1))?
            }
            RowScope::Branch | RowScope::Home => self.core.records().home_row(id.id())?,
        };
        let Some(row) = row else {
            self.release_home(&opened)?;
            return Err(Error::NotFound(id.id()));
        };
        Ok(DisclosedEntity::new(
            id.id(),
            self.disclose_home(&opened, home, &row)?,
        ))
    }

    /// Refuses unless the session may use `ability` on a row of `home`
    /// under `key`; a home write never runs on an inert branch.
    fn admit_home(&self, key: &[Value], ability: Ability) -> Result<crate::home::Fenced, Error> {
        self.core.admit(FrontDoorOp::HomeRows)?;
        let branch = self.branch()?;
        if ability == Ability::Write {
            self.core.require_live(branch)?;
        }
        let opened = self.core.open_view(branch, self.reader(), None)?;
        // Reading is for the session's purpose, on the root the rows are
        // read from; writing is for its writer.
        match ability == Ability::Write {
            true => (self.core).require(branch, writer(self.reader()), ability)?,
            false => opened.require(ability)?,
        }
        let view = &opened.view;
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
        Ok(opened)
    }

    fn release_home(&self, opened: &crate::home::Fenced) -> Result<(), Error> {
        if !self.core.rel.can_release(&[&opened.view], None)? {
            return Err(Error::ReleaseUnavailable);
        }
        Ok(())
    }

    /// `row` of `home` as the session may observe it. A home record is home
    /// metadata read by a session that may enter its branch, not a branch
    /// row: no row grant reaches it, so the rights the session holds on its
    /// branch decide each field as its policy asks, through the one
    /// disclosure of a branch record. A program never stores a secret in
    /// one; were it to, it would disclose only as a secret.
    fn disclose_home(
        &self,
        opened: &crate::home::Fenced,
        home: &HomeLayout,
        row: &[Value],
    ) -> Result<Slots, Error> {
        let policies = home.fields.iter().map(|field| field.shape().policy());
        let disclosure = opened.branch_disclosure(&RowShape::new(policies.clone()))?;
        let slots = policies.zip(home.decode(row)).enumerate();
        let answer = slots
            .map(|(at, (policy, slot))| Ok(disclosure.optional_field(at, policy, slot.as_ref())?))
            .collect();
        self.release_home(opened)?;
        answer
    }
}
