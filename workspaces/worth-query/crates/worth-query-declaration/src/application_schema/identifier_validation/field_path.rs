//! Flattened record paths are still single native field names.

use super::{validate_simple_identifier, ApplicationSchemaDeclarationDenial as Denial};

pub(in crate::application_schema) fn validate_field_identifier(path: &str) -> Result<(), Denial> {
    for segment in path.split('.') {
        let mut pieces = segment.split('[');
        let invalid = || Denial::invalid_identifier(path);
        let name = pieces.next().ok_or_else(invalid)?;
        if !worth_foundational_identities::facade::is_valid_simple_identifier(name)
            || name.contains(']')
        {
            return Err(invalid());
        }
        for index in pieces {
            let digits = index.strip_suffix(']').ok_or_else(invalid)?;
            if digits.is_empty()
                || !digits.bytes().all(|digit| digit.is_ascii_digit())
                || (digits.len() > 1 && digits.starts_with('0'))
            {
                return Err(invalid());
            }
        }
    }
    Ok(())
}

pub(in crate::application_schema) fn validate_field_locus(
    entity: &str,
    aspect: &str,
    field: &str,
) -> Result<(), Denial> {
    validate_simple_identifier(entity)?;
    validate_simple_identifier(aspect)?;
    validate_field_identifier(field)
}
