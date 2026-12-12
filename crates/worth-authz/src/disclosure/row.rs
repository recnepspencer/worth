//! A row as one audience observes it.

use std::sync::Arc;

use worth_value::{SecretEnvelope, SecretSummary, Value};

use super::{FieldPolicy, RowDisclosure, RowShape};
use crate::facts::RowRef;
use crate::kernel::{field_view, FieldAccess, FieldView};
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
    Revealable(Arc<SecretEnvelope>),
}

impl DisclosedField {
    /// Preserve this disclosure without sharing any of its allocations.
    pub fn detached(&self) -> Self {
        match self {
            Self::Value(value) => Self::Value(value.detached()),
            Self::Withheld => Self::Withheld,
            Self::Redacted(summary) => Self::Redacted(summary.clone()),
            Self::Revealable(envelope) => Self::Revealable(Arc::new(envelope.detached())),
        }
    }

    /// The value, when the field discloses one.
    pub fn value(&self) -> Option<&Value> {
        match self {
            Self::Value(value) => Some(value),
            Self::Withheld | Self::Redacted(_) | Self::Revealable(_) => None,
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
        if let ([policy], false) = (shape.policies(), values.len() == 1) {
            return Ok(Some(Self {
                row,
                fields: disclosure.listed(*policy, values)?,
            }));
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
                disclose_field(field, policy, disclosure.field_access(field), value)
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

    /// Whether the audience observes the row at all: a row of no fields (an
    /// entity's presence) wherever it is visible, any other only through a
    /// field it reads or may reveal. A row whose every field is withheld or
    /// sealed is not observed, so neither a diff, a wake nor a count tells
    /// whether it is set (S8).
    pub fn observed(&self) -> bool {
        self.fields.is_empty()
            || (self.fields.iter()).any(|field| {
                matches!(
                    field,
                    DisclosedField::Value(_) | DisclosedField::Revealable(_)
                )
            })
    }
}

impl RowDisclosure {
    /// A one-field row whose cell lists `values`, its members (none when
    /// the field is cleared), each as the audience observes field 0; a
    /// withheld or sealed field is one withheld field however many it
    /// holds, so it never tells whether it is set or how many it holds.
    fn listed(&self, policy: FieldPolicy, values: &[Value]) -> Result<Vec<DisclosedField>, Error> {
        match self.field_access(0) {
            FieldAccess::Withheld | FieldAccess::Sealed => Ok(vec![DisclosedField::Withheld]),
            access @ (FieldAccess::Observed | FieldAccess::Revealable) => (values.iter())
                .map(|value| disclose_field(0, policy, access, value))
                .collect(),
        }
    }

    /// Optional field `field` of policy `policy`, holding `value` or
    /// nothing, as the audience observes it: withheld (whether set or not)
    /// unless the record is visible and the field readable, a secret
    /// included, so a withheld or sealed field never tells whether it is
    /// set; otherwise its value, or `None` when it holds nothing.
    pub fn optional_field(
        &self,
        field: usize,
        policy: FieldPolicy,
        value: Option<&Value>,
    ) -> Result<Option<DisclosedField>, Error> {
        let access = self.field_access(field);
        match access {
            FieldAccess::Withheld | FieldAccess::Sealed => Ok(Some(DisclosedField::Withheld)),
            FieldAccess::Observed | FieldAccess::Revealable => value
                .map(|value| disclose_field(field, policy, access, value))
                .transpose(),
        }
    }

    /// Field `field` of policy `policy`, holding `value`, as the audience
    /// observes it: [`Self::optional_field`] of a field that is set.
    pub fn set_field(
        &self,
        field: usize,
        policy: FieldPolicy,
        value: &Value,
    ) -> Result<DisclosedField, Error> {
        let access = self.field_access(field);
        match access {
            FieldAccess::Withheld | FieldAccess::Sealed => Ok(DisclosedField::Withheld),
            FieldAccess::Observed | FieldAccess::Revealable => {
                disclose_field(field, policy, access, value)
            }
        }
    }
}

/// One field's projection of its [`FieldAccess`] under the verified
/// [`field_view`]. A sealed secret never appears as a plain value or a
/// revealable envelope, and a secret field never holds anything but a sealed
/// secret.
fn disclose_field(
    field: usize,
    policy: FieldPolicy,
    access: FieldAccess,
    value: &Value,
) -> Result<DisclosedField, Error> {
    let sealed_value = matches!(value, Value::Secret(_));
    match (field_view(access, policy, sealed_value), value) {
        (FieldView::Withheld, _) => Ok(DisclosedField::Withheld),
        (FieldView::Plain, value) => Ok(DisclosedField::Value(value.clone())),
        (FieldView::Revealable, Value::Secret(envelope)) => {
            Ok(DisclosedField::Revealable(envelope.clone()))
        }
        (FieldView::Redacted, Value::Secret(envelope)) => {
            Ok(DisclosedField::Redacted(envelope.summary().clone()))
        }
        (FieldView::Misplaced, _) => Err(Error::SecretOutsideSecretField { field }),
        (FieldView::Unsealed | FieldView::Revealable | FieldView::Redacted, _) => {
            Err(Error::UnsealedSecretField { field })
        }
    }
}
