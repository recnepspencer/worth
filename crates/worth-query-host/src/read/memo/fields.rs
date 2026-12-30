use super::{Confined, Error};
use worth_query_decl::{
    disclosed_slot, Declares, Disclosed, Entity, EntityRef, FieldRef, FieldType, Producer,
    WorthEntity, WorthProducer,
};

impl<P> Confined<'_, P> {
    /// Field `field` of row `id` as the reader is disclosed it: one field
    /// aspect read. Under a declared field footprint only its fields are
    /// read, and the memo moves only when they change. A row that does not
    /// exist, or that the reader may not see, reads every field as absent.
    #[inline]
    pub fn field<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
    ) -> Result<Disclosed<T>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.field::<E, T, I>(id, field)
    }
    /// The settled output on an admitted subject, tracked independently
    /// of any declared authored fields.
    #[inline]
    pub fn produced<Pr: WorthProducer, E: WorthEntity>(
        &self,
        subject: EntityRef<E>,
    ) -> Result<Option<Pr::Output>, Error>
    where
        P: Declares<Producer, Pr> + Declares<Entity, E>,
    {
        self.inner.produced::<Pr, E>(subject)
    }
}

impl super::ConfinedCore<'_> {
    fn field<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
    ) -> Result<Disclosed<T>, Error> {
        self.call.read(|| {
            self.admit_row(E::ROW_NAME, Some(id.id()))?;
            if (self.fields).is_some_and(|fields| !fields.contains(&field.id())) {
                return Err(Error::OutsideFootprint {
                    reading: self.reading,
                    row: E::ROW_NAME,
                });
            }
            self.record(id.id(), [field.index()]);
            let slot = self.snapshot.disclosed_field(id, field.index())?;
            Ok(disclosed_slot(slot.as_ref(), field.name())?)
        })
    }

    fn produced<Pr: WorthProducer, E: WorthEntity>(
        &self,
        subject: EntityRef<E>,
    ) -> Result<Option<Pr::Output>, Error> {
        self.call.read(|| {
            self.admit_row(E::ROW_NAME, Some(subject.id()))?;
            let pinned = self.snapshot.pinned()?;
            let (table, aspect) = pinned.core.lowered.produced(Pr::NAME)?;
            if table == subject.id().table() {
                self.record_aspect(subject.id(), aspect);
                self.call.evidence.borrow_mut().observe(
                    pinned,
                    worth_relational::RecordedRead::Output {
                        producer: Pr::NAME,
                        row: subject.id(),
                        aspect,
                    },
                );
            }
            self.snapshot.produced::<Pr, E>(subject)
        })
    }
}
