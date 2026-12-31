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
    lowering::AdmitsReader, lowering::Expiring, lowering::Permanent, lowering::PlatformRecord,
    lowering::RowScope, Declares, Entity, EntityRef, Record, WorthAspect, WorthEntity, WorthRecord,
    Writes,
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
    /// [owned](worth_query_decl::lowering::RecordAccess::Owned) record is read only by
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

mod operations;
