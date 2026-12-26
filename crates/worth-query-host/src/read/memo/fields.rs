use super::{Confined, Error};
use worth_query_decl::{
    disclosed_slot, Declares, Disclosed, Entity, EntityRef, FieldRef, FieldType, WorthEntity,
};
impl<P> Confined<'_, P> {
    /// Field `field` of row `id` as the reader is disclosed it: one field
    /// aspect read. Under a declared field footprint only its fields are
    /// read, and the memo moves only when they change. A row that does not
    /// exist, or that the reader may not see, reads every field as absent.
    pub fn field<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
    ) -> Result<Disclosed<T>, Error>
    where
        P: Declares<Entity, E>,
    {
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
}
