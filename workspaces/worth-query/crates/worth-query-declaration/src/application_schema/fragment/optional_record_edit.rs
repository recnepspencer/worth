//! Replaces an optional record through its installed scalar layout as one edit.
use super::record::{self, Column};
use super::record_optional::OptionalColumns;
use super::{
    AspectDefinition, ColumnKey, EntityEdit, FieldEdit, Fragment, OptionalRecordColumn, Record,
    RecordFieldDefinition, RecordRefusal, RecordRefusalKind, Shape, ValueColumns,
};
use crate::application_schema::{ApplicationFieldPresence, ApplicationValue};
use std::collections::BTreeMap;

#[doc(hidden)]
pub struct OptionalRecordEdit {
    path: &'static str,
    record_type: std::any::TypeId,
    columns: Vec<Column>,
    values: BTreeMap<String, ApplicationValue>,
}

impl<F: Fragment, E, A> EntityEdit<F, E, A> {
    /// Replaces all columns and the presence marker of an optional record field.
    /// A clear removes the occurrence. A set preserves even an empty record.
    pub fn optional_record<K>(
        mut self,
        _: OptionalRecordColumn<K>,
        change: FieldEdit<K::Value>,
    ) -> Result<Self, RecordRefusal>
    where
        K: ColumnKey<Fragment = F, Entity = E, Aspect = A>,
        F::Bindings: Record<K::Value>,
    {
        let path = K::PATH;
        let value = match change {
            FieldEdit::Keep => return Ok(self),
            FieldEdit::Set(value) => Some(value),
            FieldEdit::Clear => None,
        };
        let record_type = std::any::TypeId::of::<K::Value>();
        let scalar_record = <F::Bindings as Record<K::Value>>::record().is_scalar();
        if path.is_empty() || scalar_record && !crate::blobs::is_blob_field(record_type) {
            return Err(RecordRefusal::new(
                path,
                RecordRefusalKind::InvalidRecordPresence,
            ));
        }
        let mut columns = Vec::new();
        let mut values = BTreeMap::new();
        <F::Bindings as ValueColumns<Option<K::Value>, OptionalColumns>>::columns(
            path,
            false,
            &mut columns,
        )?;
        <F::Bindings as ValueColumns<Option<K::Value>, OptionalColumns>>::encode(
            &value,
            path,
            &mut values,
        )?;
        self.records.insert(
            path,
            OptionalRecordEdit {
                path,
                record_type,
                columns,
                values,
            },
        );
        Ok(self)
    }
}

impl OptionalRecordEdit {
    #[doc(hidden)]
    pub fn resolve(
        mut self,
        aspect: &AspectDefinition,
    ) -> Result<Vec<(&RecordFieldDefinition, Option<ApplicationValue>)>, RecordRefusal> {
        let fields = optional_record_fields(aspect, self.path, self.record_type)?;
        if fields.len() != self.columns.len() {
            return Err(RecordRefusal::new(
                self.path,
                RecordRefusalKind::InvalidRecordPresence,
            ));
        }

        self.columns
            .into_iter()
            .map(|column| {
                let field = fields
                    .iter()
                    .copied()
                    .find(|field| field.recipe().locus().field() == column.path)
                    .filter(|field| compatible(field, &column))
                    .ok_or_else(|| {
                        RecordRefusal::new(&column.path, RecordRefusalKind::WrongValueType)
                    })?;
                let value = self.values.remove(&column.path);
                Ok((field, value))
            })
            .collect()
    }
}

pub(super) fn optional_record_fields<'a>(
    aspect: &'a AspectDefinition,
    path: &str,
    record_type: std::any::TypeId,
) -> Result<Vec<&'a RecordFieldDefinition>, RecordRefusal> {
    if crate::blobs::is_blob_field(record_type) {
        return aspect
            .fields()
            .iter()
            .find(|field| {
                field.optional_record_type == Some(record_type)
                    && field.recipe().locus().field() == path
            })
            .map(|field| vec![field])
            .ok_or_else(|| RecordRefusal::new(path, RecordRefusalKind::InvalidRecordPresence));
    }
    let prefix = format!("{path}.");
    let marker = super::record_optional::marker(path);
    let fields: Vec<_> = aspect
        .fields()
        .iter()
        .filter(|field| field.recipe().locus().field().starts_with(&prefix))
        .collect();
    if !fields.iter().any(|field| {
        field.optional_record_type == Some(record_type) && field.recipe().locus().field() == marker
    }) || has_optional_ancestor(aspect, path)
    {
        return Err(RecordRefusal::new(
            path,
            RecordRefusalKind::InvalidRecordPresence,
        ));
    }
    Ok(fields)
}

fn compatible(field: &RecordFieldDefinition, column: &record::Column) -> bool {
    let expected = (column.recipe)(field.recipe().locus().clone());
    field.within_optional_record()
        && field.presence() == ApplicationFieldPresence::Optional
        && field.recipe() == &expected
        && field.content_format() == column.content.as_ref()
        && field.optional_record_type == column.optional_record_type
}

fn has_optional_ancestor(aspect: &AspectDefinition, path: &str) -> bool {
    path.match_indices('.').any(|(end, _)| {
        let ancestor = super::record_optional::marker(&path[..end]);
        aspect
            .fields()
            .iter()
            .any(|field| field.recipe().locus().field() == ancestor)
    })
}
