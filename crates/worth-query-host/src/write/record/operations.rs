use super::{
    ActionWritten, AdmitsReader, Declares, Draft, EntityRef, Error, Expiring, Permanent,
    PlatformRecord, PlatformRecordGrant, ProgramScope, Record, RecordKey, RecordPage, Timestamp,
    WorthAspect, WorthRecord, Writes,
};

impl<P: ProgramScope, A> Draft<'_, P, A> {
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

    /// Writes permanent durable action-written keyed record `record`, replacing
    /// the one under its key. Every entity its key names must be visible to the
    /// writer. Refuses governed records.
    #[inline]
    pub fn put_record<R: WorthRecord<Expiry = Permanent, Writer = ActionWritten>>(
        &mut self,
        record: R,
    ) -> Result<(), Error>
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
    pub(crate) fn write_expiring_record_inner<
        R: WorthRecord<Expiry = Expiring, Writer = ActionWritten>,
    >(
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

    /// Deletes the durable action-written keyed record of `R` under `key`.
    #[inline]
    pub fn delete_record<R: WorthRecord<Writer = ActionWritten>>(
        &mut self,
        key: &R::Key,
    ) -> Result<(), Error>
    where
        P: Declares<Record, R>,
        A: Writes<R>,
    {
        let encoded = R::encode_record_key(key)?;
        self.inner.delete_record::<R>(&encoded)
    }

    /// Durable keyed record `R` under `key`, as this attempt leaves it;
    /// `None` when there is none. Requires the action to declare `reads(R)`
    /// or `writes(R)`.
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

pub(in crate::write) struct HomeReferences {
    before: std::collections::BTreeSet<worth_id::EntityId>,
    after: std::collections::BTreeSet<worth_id::EntityId>,
}

impl crate::write::EditStageCore<'_> {
    /// Check every new target before taking even the first reference.
    /// The reads stay in the attempt if the action catches a refusal.
    pub(in crate::write) fn prepare_references(
        &mut self,
        layout: &worth_query_settle::EntityLayout,
        written: worth_query_settle::Written,
        before: &[Option<worth_value::Value>],
        after: &[Option<worth_value::Value>],
    ) -> Result<HomeReferences, Error> {
        use worth_query_decl::lowering::ReferenceCheck;

        let mut check_image = |row: &[Option<worth_value::Value>], new_image| {
            let mut records = std::collections::BTreeSet::new();
            for (index, (field, value)) in layout.fields().iter().zip(row).enumerate() {
                // Assembly excluded opaque weak inputs. A scalar slot must
                // still contain an endpoint or be empty, never encoded bytes.
                if field.shape().kind() != worth_value::ValueKind::Entity {
                    continue;
                }
                let Some(value) = value else { continue };
                let worth_value::Value::Entity(target) = value else {
                    return Err(Error::unsupported(
                        layout.name(),
                        "invalid entity reference",
                    ));
                };
                match self.core.program.reference_check(
                    (layout.name(), index),
                    self.core.lowered.is_home_entity(target.table()),
                    field.linked_relation().is_some(),
                    written.contains(index),
                    new_image,
                ) {
                    ReferenceCheck::Home => {
                        records.insert(*target);
                    }
                    ReferenceCheck::Branch => self.visible(*target)?,
                    ReferenceCheck::None => {}
                }
            }
            Ok::<_, Error>(records)
        };
        let before = check_image(before, false)?;
        let after = check_image(after, true)?;
        for target in after.difference(&before) {
            self.tx.require_record(*target)?;
        }
        Ok(HomeReferences { before, after })
    }

    pub(in crate::write) fn reference_homes(
        &mut self,
        entity: worth_id::EntityId,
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
