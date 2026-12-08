//! Optional values flatten into optional columns. Structured values carry an
//! occurrence marker so an empty record and an absent record stay distinct.
use super::record::{Column, DecodeContext};
use super::{
    ColumnPosture, Record, RecordBinding, RecordRefusal, RecordRefusalKind, Shape, ValueColumns,
};
use crate::application_schema::{
    ApplicationFieldBindingRecipe, ApplicationFieldPresence, ApplicationValue,
    BoolApplicationValueBinding,
};
use std::collections::BTreeMap;

#[doc(hidden)]
pub struct OptionalColumns;

impl<Set: Record<T>, T: 'static> ValueColumns<Option<T>, OptionalColumns> for Set {
    fn bindings(output: &mut Vec<RecordBinding>) {
        let shape = Set::record();
        if !shape.is_scalar() {
            output.push(super::record_presence::binding());
        }
        output.extend(shape.bindings());
    }

    fn columns(
        path: &str,
        equality_queryable: bool,
        output: &mut Vec<Column>,
    ) -> Result<(), RecordRefusal> {
        let shape = Set::record();
        let scalar = shape.is_scalar();
        if equality_queryable && !scalar {
            return Err(RecordRefusal::new(
                path,
                RecordRefusalKind::QueryabilityNeedsScalar,
            ));
        }

        let mut columns = shape.columns_field(path)?;
        let record_type = std::any::TypeId::of::<T>();
        for column in &mut columns {
            column.presence = ApplicationFieldPresence::Optional;
            if scalar {
                column.equality = equality_queryable;
                if crate::blobs::is_blob_field(record_type) {
                    column.within_optional_record = true;
                    column.optional_record_type = Some(record_type);
                }
            } else {
                column.within_optional_record = true;
            }
        }
        output.extend(columns);
        if !scalar {
            output.push(Column {
                content: None,
                secret: None,
                path: marker(path),
                recipe: ApplicationFieldBindingRecipe::of::<BoolApplicationValueBinding>,
                presence: ApplicationFieldPresence::Optional,
                posture: ColumnPosture::Writable,
                within_optional_record: true,
                optional_record_type: Some(record_type),
                equality: false,
                unique: false,
            });
        }
        Ok(())
    }

    fn encode(
        value: &Option<T>,
        path: &str,
        output: &mut BTreeMap<String, ApplicationValue>,
    ) -> Result<(), RecordRefusal> {
        if let Some(value) = value {
            let shape = Set::record();
            shape.encode_field_into(value, path, output)?;
            if !shape.is_scalar() {
                output.insert(marker(path), ApplicationValue::Bool(true));
            }
        }
        Ok(())
    }

    fn decode(
        values: &BTreeMap<String, ApplicationValue>,
        path: &str,
        work: &mut Self::Work<'_>,
        admission: &mut DecodeContext<'_, '_>,
    ) -> Result<Option<T>, RecordRefusal> {
        let shape = Set::record();
        let present = if shape.is_scalar() {
            values.contains_key(path)
        } else {
            record_present(values, path)?
        };
        if present {
            shape.decode_field(values, path, work, admission).map(Some)
        } else {
            Ok(None)
        }
    }
}

pub(super) fn marker(path: &str) -> String {
    format!("{path}.{}", super::record_presence::COLUMN)
}

fn record_present(
    values: &BTreeMap<String, ApplicationValue>,
    path: &str,
) -> Result<bool, RecordRefusal> {
    let marker = marker(path);
    match values.get(&marker) {
        Some(ApplicationValue::Bool(true)) => Ok(true),
        Some(_) => Err(RecordRefusal::new(
            &marker,
            RecordRefusalKind::InvalidRecordPresence,
        )),
        None => {
            let prefix = format!("{path}.");
            if let Some((orphan, _)) = values.range(prefix.clone()..).next()
                && orphan.starts_with(&prefix)
            {
                return Err(RecordRefusal::new(&marker, RecordRefusalKind::MissingField));
            }
            Ok(false)
        }
    }
}
