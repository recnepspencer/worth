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

use std::collections::BTreeSet;

use worth_authz::{Ability, FieldAccess, GrantTarget, RowShape};
use worth_home::{RecordKey, RecordPage};
use worth_id::{Derivation, Domain, EntityId};
use worth_query_decl::{
    AdmitsReader, Declares, Entity, EntityRef, Expiring, Permanent, PlatformRecord, Record,
    RowScope, WorthAspect, WorthEntity, WorthRecord, Writes,
};
use worth_value::{Timestamp, Value};

use super::Draft;
use crate::schema::HomeLayout;
use crate::Error;

/// Home-owner authority for one installed platform ledger. An independently
/// opened copy with the same durable ID cannot reuse the original grant.
pub struct PlatformRecordGrant<P> {
    issuer: std::sync::Weak<crate::home::Core>,
    home: worth_id::HomeId,
    table: worth_id::TableId,
    program: std::marker::PhantomData<fn(P) -> P>,
}

impl<P> crate::Home<P> {
    /// Register the platform service with the authority of this open home.
    pub fn platform_record_grant<R: PlatformRecord>(&self) -> Result<PlatformRecordGrant<P>, Error>
    where
        P: Declares<Record, R>,
    {
        let layout = self.core.lowered.home(R::ROW_NAME)?;
        if !layout.platform || layout.table != R::RECORD.table() {
            return Err(Error::AccessDenied {
                record: R::ROW_NAME,
            });
        }
        Ok(PlatformRecordGrant {
            issuer: std::sync::Arc::downgrade(&self.core),
            home: self.core.rel.home_id(),
            table: layout.table,
            program: std::marker::PhantomData,
        })
    }
}

impl<P> PlatformRecordGrant<P> {
    pub(crate) fn require<R: PlatformRecord>(
        &self,
        core: &std::sync::Arc<crate::home::Core>,
    ) -> Result<(), Error> {
        let layout = core.lowered.home(R::ROW_NAME)?;
        if crate::kernel::admit_platform_record_write(
            layout.platform,
            u128::from_le_bytes(self.home.to_bytes()),
            u128::from_le_bytes(core.rel.home_id().to_bytes()),
            self.table.get(),
            layout.table.get(),
        ) && self.issuer.ptr_eq(&std::sync::Arc::downgrade(core))
        {
            Ok(())
        } else {
            Err(Error::AccessDenied {
                record: R::ROW_NAME,
            })
        }
    }
}

impl<P, A> Draft<'_, P, A> {
    /// Attaches `record` to row `entity`, replacing the aspect it holds.
    #[inline]
    pub fn attach<R: WorthAspect>(
        &mut self,
        entity: EntityRef<R::Of>,
        record: R,
    ) -> Result<(), Error>
    where
        P: Declares<Record, R>,
        A: Writes<R>,
    {
        self.inner.attach::<R>(entity, record)
    }

    /// Detaches aspect record `R` from row `entity`; detaching an absent
    /// aspect writes nothing.
    #[inline]
    pub fn detach<R: WorthAspect>(&mut self, entity: EntityRef<R::Of>) -> Result<(), Error>
    where
        P: Declares<Record, R>,
        A: Writes<R>,
    {
        self.inner.detach::<R>(entity)
    }

    /// Writes permanent durable keyed record `record`, replacing the one under
    /// its key. Every entity its key names must be visible to the writer.
    /// Expiring records must be written through [`Self::write_expiring_record`].
    #[inline]
    pub fn put_record<R: WorthRecord<Expiry = Permanent>>(&mut self, record: R) -> Result<(), Error>
    where
        P: Declares<Record, R>,
        A: Writes<R>,
    {
        self.inner.put_record::<R>(record)
    }

    /// Writes the platform's own record of what this action did. It asks no
    /// `Write` on the branch and no declaration of the action: it says only
    /// what the rest of the commit already may.
    #[doc(hidden)]
    pub fn put_platform_record<R: PlatformRecord>(
        &mut self,
        grant: &PlatformRecordGrant<P>,
        record: R,
    ) -> Result<(), Error>
    where
        P: Declares<Record, R>,
    {
        grant.require::<R>(self.inner.core)?;
        self.inner.put_platform_record::<R>(record)
    }

    /// The platform's own record under `key`, tracked like any other read.
    #[doc(hidden)]
    pub fn platform_record<R: PlatformRecord>(
        &mut self,
        grant: &PlatformRecordGrant<P>,
        key: &[Value],
    ) -> Result<Option<R>, Error>
    where
        P: Declares<Record, R>,
    {
        grant.require::<R>(self.inner.core)?;
        self.inner.record::<R>(key)
    }

    /// Writes declared expiring keyed record `record` with explicit expiry
    /// timestamp `expires_at`, indexing it for bounded Maintenance sweeping.
    #[inline]
    pub fn write_expiring_record<R: WorthRecord<Expiry = Expiring>>(
        &mut self,
        record: R,
        expires_at: Timestamp,
    ) -> Result<(), Error>
    where
        P: Declares<Record, R>,
        A: Writes<R>,
    {
        self.inner.write_expiring_record::<R>(record, expires_at)
    }

    /// Scans up to `limit` live keyed records of `R` whose encoded key starts
    /// with `prefix`, strictly after `after`, joining this attempt's read set
    /// and enforcing tracked entity-key visibility on every returned record.
    #[inline]
    pub fn scan_records<R: WorthRecord>(
        &mut self,
        prefix: &[u8],
        after: Option<&RecordKey>,
        limit: usize,
    ) -> Result<RecordPage<R>, Error>
    where
        P: Declares<Record, R>,
        R::Access: AdmitsReader<A, R>,
    {
        self.inner.scan_records::<R>(prefix, after, limit)
    }

    /// As [`Self::scan_records`], using caller-pinned expiry cutoff `at` so
    /// multi-page scans and signed outputs share one consistent timestamp.
    #[inline]
    pub fn scan_records_at<R: WorthRecord>(
        &mut self,
        prefix: &[u8],
        after: Option<&RecordKey>,
        limit: usize,
        at: Timestamp,
    ) -> Result<RecordPage<R>, Error>
    where
        P: Declares<Record, R>,
        R::Access: AdmitsReader<A, R>,
    {
        self.inner.scan_records_at::<R>(prefix, after, limit, at)
    }

    /// Deletes the durable keyed record of `R` under `key`, one value per
    /// key field in key order.
    #[inline]
    pub fn delete_record<R: WorthRecord>(&mut self, key: &[Value]) -> Result<(), Error>
    where
        P: Declares<Record, R>,
        A: Writes<R>,
    {
        self.inner.delete_record::<R>(key)
    }

    /// Durable keyed record `R` under `key`, one value per key field in
    /// key order, as this attempt leaves it; `None` when there is none.
    /// The read joins the attempt's read set: a commit that changes the
    /// record meanwhile makes the attempt run again on the new head rather
    /// than land over a record it never read. Refused unless the writer may
    /// read the branch and observe every field of the record. An
    /// [owned](worth_query_decl::RecordAccess::Owned) record is read only by
    /// an action declaring that it reads or writes it.
    #[inline]
    pub fn record<R: WorthRecord>(&mut self, key: &[Value]) -> Result<Option<R>, Error>
    where
        P: Declares<Record, R>,
        R::Access: AdmitsReader<A, R>,
    {
        self.inner.record::<R>(key)
    }

    /// Inserts `row` as a new home entity.
    #[inline]
    pub fn insert_home<E: WorthEntity>(&mut self, row: E) -> Result<EntityRef<E>, Error>
    where
        P: Declares<Entity, E>,
        A: Writes<E>,
    {
        self.inner.insert_home::<E>(row)
    }

    /// Replaces every field of home entity `id` with `row`'s.
    #[inline]
    pub fn put_home<E: WorthEntity>(&mut self, id: EntityRef<E>, row: E) -> Result<(), Error>
    where
        P: Declares<Entity, E>,
        A: Writes<E>,
    {
        self.inner.put_home::<E>(id, row)
    }

    /// Deletes home entity `id`; refused while any branch head references
    /// it.
    #[inline]
    pub fn delete_home<E: WorthEntity>(&mut self, id: EntityRef<E>) -> Result<(), Error>
    where
        P: Declares<Entity, E>,
        A: Writes<E>,
    {
        self.inner.delete_home::<E>(id)
    }
}

impl crate::write::DraftCore<'_> {
    pub(super) fn attach<R: WorthAspect>(
        &mut self,
        entity: EntityRef<R::Of>,
        record: R,
    ) -> Result<(), Error> {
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

    pub(super) fn detach<R: WorthAspect>(&mut self, entity: EntityRef<R::Of>) -> Result<(), Error> {
        let aspect = self.core.lowered.aspect(R::ROW_NAME)?.aspect;
        self.visible(entity.id())?;
        if self.tx.get(entity.id(), aspect)?.is_some() {
            self.tx.remove(entity.id(), aspect)?;
            self.log.wrote(R::ROW_NAME);
        }
        Ok(())
    }

    pub(super) fn put_record<R: WorthRecord<Expiry = Permanent>>(
        &mut self,
        record: R,
    ) -> Result<(), Error> {
        let home = self.home(R::ROW_NAME)?;
        let (key, row) = home.keyed(record.into_slots()?)?;
        self.keyed(&home, &key, Some(row))
    }

    pub(super) fn put_platform_record<R: PlatformRecord>(
        &mut self,
        record: R,
    ) -> Result<(), Error> {
        let home = self.core.lowered.home(R::ROW_NAME)?.clone();
        self.admit_durable_place(R::ROW_NAME, home.key.is_some())?;
        let (key, row) = home.keyed(record.into_slots()?)?;
        self.keyed(&home, &key, Some(row))
    }

    pub(super) fn write_expiring_record<R: WorthRecord<Expiry = Expiring>>(
        &mut self,
        record: R,
        expires_at: Timestamp,
    ) -> Result<(), Error> {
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
            prefix,
            after,
            limit,
            at,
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

    pub(super) fn delete_record<R: WorthRecord>(&mut self, key: &[Value]) -> Result<(), Error> {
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
        if home.scope != RowScope::Home {
            return Err(Error::unsupported(
                home.name,
                "a volatile row is observed through the session, never read by an action",
            ));
        }
        self.require_tracked(Ability::Read)?;
        let shape = RowShape::new(home.fields.iter().map(|field| field.shape().policy()));
        let disclosure = self.view.branch_disclosure(&shape)?;
        let disclosure = disclosure.ok_or_else(|| self.missing(Ability::Enter))?;
        for (at, field) in home.fields.iter().enumerate() {
            let access = disclosure.field_access(at);
            if !matches!(access, FieldAccess::Observed | FieldAccess::Revealable) {
                return Err(Error::Withheld {
                    field: field.name(),
                });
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

    pub(super) fn insert_home<E: WorthEntity>(&mut self, row: E) -> Result<EntityRef<E>, Error> {
        let home = self.home(E::ROW_NAME)?;
        let slot = Derivation::new(Domain::HomeEntity)
            .fixed(&self.tx.base_head().to_bytes())
            .fixed(&self.view.audience().principal().to_le_bytes())
            .fixed(&self.core.now()?.unix_micros().to_le_bytes())
            .u64(worth_id::usize_to_u64(self.log.homes))
            .slot();
        let id = EntityId::new(home.table, slot, 0);
        if self.tx.record(id)?.is_some() {
            return Err(Error::unsupported(
                E::ROW_NAME,
                "a minted home entity id is taken; run the action again",
            ));
        }
        self.tx.put_record(id, home.encode(row.into_slots()?)?)?;
        Ok(EntityRef::new(id)?)
    }

    pub(super) fn put_home<E: WorthEntity>(
        &mut self,
        id: EntityRef<E>,
        row: E,
    ) -> Result<(), Error> {
        let home = self.home(E::ROW_NAME)?;
        self.tx.record(id.id())?.ok_or(Error::NotFound(id.id()))?;
        Ok(self
            .tx
            .put_record(id.id(), home.encode(row.into_slots()?)?)?)
    }

    pub(super) fn delete_home<E: WorthEntity>(&mut self, id: EntityRef<E>) -> Result<(), Error> {
        self.home(E::ROW_NAME)?;
        self.tx.record(id.id())?.ok_or(Error::NotFound(id.id()))?;
        Ok(self.tx.delete_record(id.id())?)
    }

    /// The layout of durable home row `name`, once this action may write
    /// it; the write is logged so the action's declaration confines it.
    fn home(&mut self, name: &'static str) -> Result<HomeLayout, Error> {
        let home = self.core.lowered.home(name)?.clone();
        if home.platform {
            return Err(Error::AccessDenied { record: name });
        }
        if home.scope != RowScope::Home {
            return Err(Error::unsupported(
                name,
                "only a home entity is written whole by an action",
            ));
        }
        self.admit_durable(name, home.key.is_some())?;
        self.log.wrote(name);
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
            return Err(Error::SpeculativeEffect { action: name });
        }
        let branch = self.view.branch();
        if !keyed || self.core.rel.branch(branch)?.execution != worth_relational::Execution::Feature
        {
            self.core.require_live(branch)?;
        }
        Ok(())
    }
}

pub(super) struct HomeReferences {
    before: BTreeSet<EntityId>,
    after: BTreeSet<EntityId>,
}

impl crate::write::EditStageCore<'_> {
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
                .filter_map(|value| {
                    if let Value::Entity(target) = value
                        && lowered.is_home_entity(target.table())
                    {
                        Some(*target)
                    } else {
                        None
                    }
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
