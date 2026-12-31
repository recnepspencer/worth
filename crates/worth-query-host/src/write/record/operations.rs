use super::{
    AdmitsReader, Declares, Draft, Entity, EntityRef, Error, Expiring, Permanent, PlatformRecord,
    PlatformRecordGrant, Record, RecordKey, RecordPage, Timestamp, WorthAspect, WorthEntity,
    WorthRecord, Writes,
};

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
        key: &R::Key,
    ) -> Result<Option<R>, Error>
    where
        P: Declares<Record, R>,
    {
        grant.require::<R>(self.inner.core)?;
        let encoded = R::encode_record_key(key)?;
        self.inner.record::<R>(&encoded)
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

    /// Deletes the durable keyed record of `R` under `key`.
    #[inline]
    pub fn delete_record<R: WorthRecord>(&mut self, key: &R::Key) -> Result<(), Error>
    where
        P: Declares<Record, R>,
        A: Writes<R>,
    {
        let encoded = R::encode_record_key(key)?;
        self.inner.delete_record::<R>(&encoded)
    }

    /// Durable keyed record `R` under `key`, as this attempt leaves it;
    /// `None` when there is none.
    /// The read joins the attempt's read set: a commit that changes the
    /// record meanwhile makes the attempt run again on the new head rather
    /// than land over a record it never read. Refused unless the writer may
    /// read the branch and observe every field of the record. An
    /// [owned](worth_query_decl::lowering::RecordAccess::Owned) record is read only by
    /// an action declaring that it reads or writes it.
    #[inline]
    pub fn record<R: WorthRecord>(&mut self, key: &R::Key) -> Result<Option<R>, Error>
    where
        P: Declares<Record, R>,
        R::Access: AdmitsReader<A, R>,
    {
        let encoded = R::encode_record_key(key)?;
        self.inner.record::<R>(&encoded)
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
