//! Aspect records, home entities and keyed records written by an action.
//! An aspect record is attached to or detached from a visible row,
//! exclusive with its `one_of` group. A home entity or a durable keyed
//! record is written in the action's own commit, so it lands exactly when
//! the commit does, but it never forks or rewinds: an action on a
//! preview branch never writes one, and writing one needs `Write` on
//! the branch itself. A branch row whose field names a home entity keeps
//! it alive: deleting a home entity a branch head references refuses. An
//! action reads a durable keyed record through its own transaction, so a
//! read-check-write of one is atomic, and reads a sealed secret in one
//! only when its actor may reveal it.

use worth_authz::{Ability, FieldAccess, GrantTarget, RowShape};
use worth_home::{RecordKey, RecordPage};
use worth_id::EntityId;
use worth_query_decl::lowering::{
    ActionWritten, AdmitsReader, Declares, EditVerb, Expiring, Permanent, PlatformRecord,
    ProgramScope, Record, RecordWriter, RowScope, WorthAspect, WorthRecord, Writes,
};
use worth_query_decl::EntityRef;
use worth_value::{Timestamp, Value};

use super::Draft;
use crate::Error;
use worth_query_settle::HomeLayout;

use worth_query_runtime::PlatformRecordGrant;

mod operations;
pub(super) use operations::HomeReferences;

impl crate::write::DraftCore<'_> {
    pub(super) fn attach<R: WorthAspect>(
        &mut self,
        entity: EntityRef<R::Of>,
        record: R,
    ) -> Result<(), Error> {
        let aspect = self.core.lowered.aspect(R::ROW_NAME)?;
        let fields = (aspect.fields().iter().zip(record.into_slots()?))
            .map(|(field, slot)| {
                slot.unwrap_or_else(|| worth_query_settle::empty_slot(field.shape().kind()))
            })
            .collect();
        self.visible(entity.id())?;
        self.tx.put(entity.id(), aspect.aspect(), fields)?;
        self.log.wrote(R::ROW_NAME, self.active_action);
        Ok(())
    }

    pub(super) fn detach<R: WorthAspect>(&mut self, entity: EntityRef<R::Of>) -> Result<(), Error> {
        let aspect = self.core.lowered.aspect(R::ROW_NAME)?.aspect();
        self.visible(entity.id())?;
        if self.tx.get(entity.id(), aspect)?.is_some() {
            self.tx.remove(entity.id(), aspect)?;
            self.log.wrote(R::ROW_NAME, self.active_action);
        }
        Ok(())
    }

    pub(super) fn put_record<R: WorthRecord<Expiry = Permanent, Writer = ActionWritten>>(
        &mut self,
        record: R,
    ) -> Result<(), Error> {
        if !worth_query_runtime::admit_record_writer(
            false,
            R::RECORD.writer() == RecordWriter::Governance,
        ) {
            return Err(Error::unsupported(
                R::ROW_NAME,
                "governed records cannot be written by ordinary actions; write through Home::govern",
            ));
        }
        let home = self.home(R::ROW_NAME)?;
        let (key, row) = home.keyed(record.into_slots()?)?;
        self.keyed(&home, &key, Some(row))
    }

    pub(super) fn put_platform_record<R: PlatformRecord>(
        &mut self,
        record: R,
    ) -> Result<(), Error> {
        let home = self.core.lowered.home(R::ROW_NAME)?.clone();
        self.admit_durable_place(R::ROW_NAME, home.key().is_some())?;
        let (key, row) = home.keyed(record.into_slots()?)?;
        self.keyed(&home, &key, Some(row))
    }

    pub(super) fn write_expiring_record<
        R: WorthRecord<Expiry = Expiring, Writer = ActionWritten>,
    >(
        &mut self,
        record: R,
        expires_at: Timestamp,
    ) -> Result<(), Error> {
        if !worth_query_runtime::admit_record_writer(
            false,
            R::RECORD.writer() == RecordWriter::Governance,
        ) {
            return Err(Error::unsupported(
                R::ROW_NAME,
                "governed records cannot be written by ordinary actions; write through Home::govern",
            ));
        }
        let home = self.home(R::ROW_NAME)?;
        let slots = record.into_slots()?;
        let key = home.key_of(&slots)?;
        self.require_key_visible(&key)?;
        crate::home::write_expiring_keyed(self.tx, &home, &key, home.encode(slots)?, expires_at)
    }

    pub(super) fn scan_records<R: WorthRecord>(
        &mut self,
        prefix: &[u8],
        after: Option<&RecordKey>,
        limit: usize,
    ) -> Result<RecordPage<R>, Error> {
        let now = self.core.now()?;
        self.scan_records_at(prefix, after, limit, now)
    }

    pub(super) fn scan_records_at<R: WorthRecord>(
        &mut self,
        prefix: &[u8],
        after: Option<&RecordKey>,
        limit: usize,
        at: Timestamp,
    ) -> Result<RecordPage<R>, Error> {
        let home = self.core.lowered.home(R::ROW_NAME)?.clone();
        self.require_home_read(&home)?;
        let created = &self.log.fields.created;
        crate::home::scan_keyed_filtered(
            self.tx,
            &home,
            crate::home::KeyedScan {
                prefix,
                after,
                limit,
                now: at,
            },
            |tx, key_vals| {
                for value in key_vals {
                    if let Value::Entity(entity) = value
                        && !created.contains(entity)
                        && !tx.field_reader()?.visible(*entity)?
                    {
                        return Ok(false);
                    }
                }
                Ok(true)
            },
        )
    }

    pub(super) fn delete_record<R: WorthRecord<Writer = ActionWritten>>(
        &mut self,
        key: &[Value],
    ) -> Result<(), Error> {
        if !worth_query_runtime::admit_record_writer(
            false,
            R::RECORD.writer() == RecordWriter::Governance,
        ) {
            return Err(Error::unsupported(
                R::ROW_NAME,
                "governed records cannot be deleted by ordinary actions; write through Home::govern",
            ));
        }
        let home = self.home(R::ROW_NAME)?;
        self.keyed(&home, key, None)
    }

    pub(super) fn record<R: WorthRecord>(&mut self, key: &[Value]) -> Result<Option<R>, Error> {
        let home = self.core.lowered.home(R::ROW_NAME)?.clone();
        self.require_home_read(&home)?;
        self.require_key_visible(key)?;
        let row = crate::home::read_keyed(self.tx, &home, key, self.core.now()?)?;
        Ok(row
            .map(|row| R::from_slots(&home.decode(&row)))
            .transpose()?)
    }

    fn require_home_read(&mut self, home: &HomeLayout) -> Result<(), Error> {
        if home.scope() != RowScope::Home {
            return Err(Error::unsupported(
                home.name(),
                "a volatile row is observed through the session, never read by an action",
            ));
        }
        self.require_tracked(Ability::Read)?;
        let shape = RowShape::new(home.fields().iter().map(|field| field.shape().policy()));
        let disclosure = self.view.branch_disclosure(&shape)?;
        let disclosure = disclosure.ok_or_else(|| self.missing(Ability::Enter))?;
        for (at, field) in home.fields().iter().enumerate() {
            let access = disclosure.field_access(at);
            if !matches!(access, FieldAccess::Observed | FieldAccess::Revealable) {
                return Err(worth_query_runtime::error_from_inner(
                    worth_query_runtime::ErrorInner::Withheld {
                        field: field.name(),
                    },
                ));
            }
        }
        Ok(())
    }

    fn require_key_visible(&mut self, key: &[Value]) -> Result<(), Error> {
        for value in key {
            if let Value::Entity(entity) = value {
                self.visible(*entity)?;
            }
        }
        Ok(())
    }

    /// Refuses unless the writer holds `ability` on the branch, decided
    /// through the transaction so a revocation meanwhile, or a grant
    /// window closing before the seal, conflicts it.
    pub(super) fn require_tracked(&mut self, ability: Ability) -> Result<(), Error> {
        match self.tx.allows_on_branch(ability)? {
            true => Ok(()),
            false => Err(self.missing(ability)),
        }
    }

    fn missing(&self, ability: Ability) -> Error {
        worth_authz::Error::MissingRight {
            principal: self.view.audience().principal(),
            ability,
            target: GrantTarget::Branch(self.view.branch()),
        }
        .into()
    }

    fn keyed(
        &mut self,
        home: &HomeLayout,
        key: &[Value],
        fields: Option<Vec<Value>>,
    ) -> Result<(), Error> {
        self.require_key_visible(key)?;
        crate::home::write_keyed(self.tx, home, key, fields)
    }

    pub(super) fn insert_home<E: worth_query_decl::lowering::WorthEntity>(
        &mut self,
        row: E,
    ) -> Result<worth_query_decl::EntityRef<E>, Error> {
        let home = self.home_slot(E::ROW_NAME, None, EditVerb::Insert)?;
        let slot = worth_id::Derivation::new(worth_id::Domain::HomeEntity)
            .fixed(&self.tx.base_head().to_bytes())
            .fixed(&self.view.audience().principal().to_le_bytes())
            .fixed(&self.core.now()?.unix_micros().to_le_bytes())
            .u64(worth_id::usize_to_u64(self.log.homes))
            .slot();
        let id = EntityId::new(home.table(), slot, 0);
        if self.tx.record(id)?.is_some() {
            return Err(Error::unsupported(
                E::ROW_NAME,
                "a minted home entity id is taken; run the action again",
            ));
        }
        self.tx.put_record(id, home.encode(row.into_slots()?)?)?;
        self.log.fields.born(id);
        Ok(worth_query_decl::EntityRef::new(id)?)
    }

    pub(super) fn set_home<
        E: worth_query_decl::lowering::WorthEntity,
        T: worth_query_decl::lowering::FieldType,
        I,
    >(
        &mut self,
        id: worth_query_decl::EntityRef<E>,
        field: worth_query_decl::lowering::FieldRef<E, T, I>,
        value: T,
    ) -> Result<(), Error> {
        let home = self.home_slot(E::ROW_NAME, Some(field.index()), EditVerb::Set)?;
        let existing = self
            .tx
            .record(id.id())?
            .ok_or(Error::not_found_entity(id.id()))?;
        let mut slots = home.decode(&existing);
        let Some(slot) = slots.get_mut(field.index()) else {
            return Err(Error::unsupported(
                E::ROW_NAME,
                "a row has one slot per declared field",
            ));
        };
        *slot = value.write_slot()?;
        self.tx.put_record(id.id(), home.encode(slots)?)?;
        Ok(())
    }

    pub(super) fn delete_home<E: worth_query_decl::lowering::WorthEntity>(
        &mut self,
        id: worth_query_decl::EntityRef<E>,
    ) -> Result<(), Error> {
        self.home_slot(E::ROW_NAME, None, EditVerb::Delete)?;
        self.tx
            .record(id.id())?
            .ok_or(Error::not_found_entity(id.id()))?;
        Ok(self.tx.delete_record(id.id())?)
    }

    /// The layout of durable home row `name`, once this action may write
    /// it whole; the write is logged so the action's declaration confines it.
    fn home(&mut self, name: &'static str) -> Result<HomeLayout, Error> {
        self.home_slot(name, None, EditVerb::Other)
    }

    /// The layout of durable home row `name`, logging a whole-row (`None`) or
    /// single-field (`Some(slot)`) write so field-scoped `writes(HomeRow::FIELD)`
    /// actions can update declared slots while still confining undeclared fields.
    fn home_slot(
        &mut self,
        name: &'static str,
        slot: Option<usize>,
        verb: EditVerb,
    ) -> Result<HomeLayout, Error> {
        let home = self.core.lowered.home(name)?.clone();
        if home.platform() {
            return Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::AccessDenied { record: name },
            ));
        }
        if home.scope() != RowScope::Home {
            return Err(Error::unsupported(
                name,
                "only a home entity is written whole by an action",
            ));
        }
        self.admit_durable(name, home.key().is_some())?;
        self.log.fields.wrote.insert(super::SlotWrite {
            verb,
            row: name,
            slot,
            writer: self.active_action,
            born: false,
            matches_initial: false,
        });
        self.log.homes += 1;
        Ok(home)
    }

    /// Refuses a durable home write named `name` on a speculative or inert
    /// branch, or by a writer without `Write` on the branch from now until
    /// the commit seals.
    pub(super) fn admit_durable(&mut self, name: &'static str, keyed: bool) -> Result<(), Error> {
        self.admit_durable_place(name, keyed)?;
        self.require_tracked(Ability::Write)
    }

    fn admit_durable_place(&mut self, name: &'static str, keyed: bool) -> Result<(), Error> {
        if self.tx.is_merging() {
            return Err(Error::unsupported(
                name,
                "a signed merge cannot write independent home records",
            ));
        }
        if self.core.speculative(self.view.branch())? {
            return Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::SpeculativeEffect { action: name },
            ));
        }
        let branch = self.view.branch();
        if !keyed || self.core.rel.branch(branch)?.execution != worth_relational::Execution::Feature
        {
            self.core.require_live(branch)?;
        }
        Ok(())
    }
}
