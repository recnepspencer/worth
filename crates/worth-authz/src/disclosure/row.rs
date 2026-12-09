//! A row as one audience observes it.

use worth_value::{SecretEnvelope, SecretSummary, Value};

use super::{FieldPolicy, RowDisclosure, RowShape};
use crate::facts::RowRef;
use crate::Error;

/// One field of a disclosed row.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DisclosedField {
    /// The stored value.
    Value(Value),
    /// A field the audience may not observe; it carries nothing.
    Withheld,
    /// A secret field shown as its summary only.
    Redacted(SecretSummary),
    /// A secret field the audience may reveal: both read and reveal hold.
    /// Opening it still goes through the key provider.
    Revealable(SecretEnvelope),
}

impl DisclosedField {
    /// The value, when the field discloses one.
    pub fn value(&self) -> Option<&Value> {
        match self {
            Self::Value(value) => Some(value),
            _ => None,
        }
    }

    /// Whether the field may influence the audience's observations.
    pub fn influence_bit(&self) -> bool {
        !matches!(self, Self::Withheld)
    }
}

/// A visible row, holding only what the audience may observe. Every
/// post-disclosure operation in this crate reads rows through this type, so
/// none can read a withheld field or a hidden row.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DisclosedRow {
    row: RowRef,
    fields: Vec<DisclosedField>,
}

impl DisclosedRow {
    /// Projects `values` through `disclosure`. A hidden row projects to
    /// `None` without its values being read; a withheld field is never read,
    /// so malformed hidden data cannot surface as an error either.
    pub(crate) fn project(
        row: RowRef,
        shape: &RowShape,
        disclosure: &RowDisclosure,
        values: &[Value],
    ) -> Result<Option<Self>, Error> {
        if !disclosure.is_visible() {
            return Ok(None);
        }
        if values.len() != shape.len() {
            return Err(Error::FieldCountMismatch {
                expected: shape.len(),
                found: values.len(),
            });
        }
        let fields = shape
            .policies()
            .iter()
            .zip(values)
            .enumerate()
            .map(|(field, (&policy, value))| {
                if !disclosure.field_mask().influence_bit(field) {
                    return Ok(DisclosedField::Withheld);
                }
                let revealable = disclosure.reveal_mask().influence_bit(field);
                disclose_field(field, policy, revealable, value)
            })
            .collect::<Result<_, _>>()?;
        Ok(Some(Self { row, fields }))
    }

    pub fn row(&self) -> RowRef {
        self.row
    }

    /// The field at `field`, or `None` past the row's width.
    pub fn field(&self, field: usize) -> Option<&DisclosedField> {
        self.fields.get(field)
    }

    pub fn fields(&self) -> &[DisclosedField] {
        &self.fields
    }

    /// Whether `field` may influence the audience's observations.
    pub fn influence_bit(&self, field: usize) -> bool {
        self.field(field).is_some_and(DisclosedField::influence_bit)
    }
}

/// One disclosed field's projection. A sealed secret never appears as a plain
/// value, and a secret field never holds anything but a sealed secret.
fn disclose_field(
    field: usize,
    policy: FieldPolicy,
    revealable: bool,
    value: &Value,
) -> Result<DisclosedField, Error> {
    match (policy, value) {
        (FieldPolicy::Secret, Value::Secret(envelope)) if revealable => {
            Ok(DisclosedField::Revealable(envelope.clone()))
        }
        (FieldPolicy::Secret, Value::Secret(envelope)) => {
            Ok(DisclosedField::Redacted(envelope.summary().clone()))
        }
        (FieldPolicy::Secret, _) => Err(Error::UnsealedSecretField { field }),
        (_, Value::Secret(_)) => Err(Error::SecretOutsideSecretField { field }),
        (_, value) => Ok(DisclosedField::Value(value.clone())),
    }
}
