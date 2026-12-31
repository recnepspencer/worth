use super::{
    AdmitsReader, Declares, Draft, EntityRef, Error, Expiring, Permanent, PlatformRecord,
    PlatformRecordGrant, Record, RecordKey, RecordPage, Timestamp, WorthAspect, WorthRecord,
    Writes,
};

impl<P, A> Draft<'_, P, A> {
    #[inline]
    pub(crate) fn set_aspect_inner<R: WorthAspect>(
        &mut self,
        entity: EntityRef<R::Of>,
        record: Option<R>,
    ) -> Result<(), Error>
    where
        P: Declares<Record, R>,
        A: Writes<R>,
    {
        match record {
            Some(record) => self.inner.attach::<R>(entity, record),
            None => self.inner.detach::<R>(entity),
        }
    }

    /// Writes permanent durable keyed record `record`, replacing the one under
    /// its key. Every entity its key names must be visible to the writer.
    #[inline]
    pub fn put_record<R: WorthRecord<Expiry = Permanent>>(&mut self, record: R) -> Result<(), Error>
    where
        P: Declares<Record, R>,
        A: Writes<R>,
    {
        self.inner.put_record::<R>(record)
    }

    /// Writes the platform's own record of what this action did.
    #[doc(hidden)]
    pub(crate) fn put_platform_record_inner<R: PlatformRecord>(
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
    pub(crate) fn platform_record_inner<R: PlatformRecord>(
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

    #[inline]
    pub(crate) fn write_expiring_record_inner<R: WorthRecord<Expiry = Expiring>>(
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

    #[inline]
    pub(crate) fn scan_records_inner<R: WorthRecord>(
        &mut self,
        prefix: &[u8],
        after: Option<&RecordKey>,
        limit: usize,
        at: Option<Timestamp>,
    ) -> Result<RecordPage<R>, Error>
    where
        P: Declares<Record, R>,
        R::Access: AdmitsReader<A, R>,
    {
        match at {
            Some(at) => self.inner.scan_records_at::<R>(prefix, after, limit, at),
            None => self.inner.scan_records::<R>(prefix, after, limit),
        }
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
}
