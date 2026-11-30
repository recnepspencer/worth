//! SDK structural columns are emitted once after the owning row codec.
use super::AspectDefinition;
use crate::application_schema::{
    fragment::{EncodedRecord, Record, RecordRefusal, RecordRefusalKind},
    ApplicationScalarValueBinding, ApplicationValue, BoolApplicationValueBinding,
};
use std::{
    any::{Any, TypeId},
    collections::BTreeMap,
};

type Columns = BTreeMap<String, ApplicationValue>;

impl AspectDefinition {
    #[inline(always)]
    pub fn encode<Set: Record<T>, T: 'static>(&self, value: &T) -> Result<Columns, RecordRefusal> {
        self.encode_record(TypeId::of::<Set>(), TypeId::of::<T>(), value)
    }

    /// Completes a row encoded before its definition was known. The result is
    /// exactly what [`Self::encode`] returns for the same row.
    #[doc(hidden)]
    pub fn admit_encoded(&self, record: EncodedRecord) -> Result<Columns, RecordRefusal> {
        self.require_row(record.set, record.row)?;
        let columns = record
            .columns
            .map_err(|refusal| refusal.within(self.path()))?
            .into_iter()
            .map(|(column, value)| (format!("{}.{column}", self.path()), value))
            .collect();
        self.mark_root_presence(columns)
    }

    fn encode_record(
        &self,
        set: TypeId,
        row: TypeId,
        value: &dyn Any,
    ) -> Result<Columns, RecordRefusal> {
        self.require_row(set, row)?;
        self.mark_root_presence(self.binding().encode(value, self.path())?)
    }

    fn require_row(&self, set: TypeId, row: TypeId) -> Result<(), RecordRefusal> {
        if self.binding().binding_set() != set || self.binding().value_type() != row {
            return Err(RecordRefusal::new(
                self.path(),
                RecordRefusalKind::WrongValueType,
            ));
        }
        Ok(())
    }

    fn mark_root_presence(&self, mut encoded: Columns) -> Result<Columns, RecordRefusal> {
        for field in self.fields().iter().filter(|field| field.root_presence()) {
            let path = field.path();
            let value = BoolApplicationValueBinding::encode(&true)
                .map_err(|cause| RecordRefusal::new(path, RecordRefusalKind::Encode(cause)))?;
            encoded.insert(path.to_owned(), value);
        }
        Ok(encoded)
    }
}
