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
        if path.is_empty() || <F::Bindings as Record<K::Value>>::record().is_scalar() {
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
        let prefix = format!("{}.", self.path);
        let marker = super::record_optional::marker(self.path);
        let fields = aspect
            .fields()
            .iter()
            .filter(|field| field.recipe().locus().field().starts_with(&prefix))
            .collect::<Vec<_>>();
        if fields.len() != self.columns.len()
            || !fields.iter().any(|field| {
                field.optional_record_type.is_some() && field.recipe().locus().field() == marker
            })
            || has_optional_ancestor(aspect, self.path)
        {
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
