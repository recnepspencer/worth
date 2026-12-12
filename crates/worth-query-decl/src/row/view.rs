//! A row as one reader observes it: the typed view `#[derive(WorthSchema)]`
//! generates for every entity. An open field shows as its value, a
//! sensitive or capability-gated field as [`Disclosed<T>`], and a secret as
//! [`Sealed<T>`], so the type says what a reader may be refused.

use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;

use worth_authz::{DisclosedField, DisclosedOptional};
use worth_value::{SecretEnvelope, SecretField, SecretSummary, ValueKind, WorthBinaryValue};

use super::{FieldDecl, WorthRow};
use crate::field::{kind_mismatch, FieldType};
use crate::Error;

/// What a reader observes of a sensitive or capability-gated field:
/// present, absent, or withheld, and a withheld field never tells which of
/// the first two it is.
pub type Disclosed<T> = DisclosedOptional<T>;

/// A secret field whose plaintext is `T`, as a reader observes it. It
/// never holds plaintext: revealing goes through key custody.
pub struct Sealed<T> {
    seal: Seal,
    plaintext: PhantomData<fn() -> T>,
}

/// What a reader observes of a secret field.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Seal {
    /// The reader may reveal it: its envelope, opened only through key
    /// custody.
    Revealable(Arc<SecretEnvelope>),
    /// The reader sees its summary only.
    Redacted(SecretSummary),
    /// An optional secret the reader may reveal, holding nothing.
    Absent,
    /// The reader may not observe the field, set or not.
    Withheld,
}

impl<T> Sealed<T> {
    pub fn seal(&self) -> &Seal {
        &self.seal
    }

    /// The envelope, when the reader may reveal it.
    pub fn envelope(&self) -> Option<&SecretEnvelope> {
        match &self.seal {
            Seal::Revealable(envelope) => Some(envelope.as_ref()),
            Seal::Redacted(_) | Seal::Absent | Seal::Withheld => None,
        }
    }

    fn of(
        slot: Option<&DisclosedField>,
        field: &'static str,
        optional: bool,
    ) -> Result<Self, Error> {
        let seal = match slot {
            None if optional => Seal::Absent,
            None => {
                return Err(Error::MissingField {
                    field: field.to_owned(),
                })
            }
            Some(DisclosedField::Revealable(envelope)) => Seal::Revealable(envelope.clone()),
            Some(DisclosedField::Redacted(summary)) => Seal::Redacted(summary.clone()),
            Some(DisclosedField::Withheld) => Seal::Withheld,
            Some(DisclosedField::Value(value)) => {
                return Err(kind_mismatch(ValueKind::Secret, value).for_field(field))
            }
        };
        Ok(Self {
            seal,
            plaintext: PhantomData,
        })
    }
}

impl<T> Clone for Sealed<T> {
    fn clone(&self) -> Self {
        Self {
            seal: self.seal.clone(),
            plaintext: PhantomData,
        }
    }
}

impl<T> PartialEq for Sealed<T> {
    fn eq(&self, other: &Self) -> bool {
        self.seal == other.seal
    }
}

impl<T> Eq for Sealed<T> {}

impl<T> fmt::Debug for Sealed<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.seal.fmt(f)
    }
}

/// How a field type shows in a row view: itself when `SECRET` is false,
/// sealed when it is. The derive picks `SECRET` from the type's shape, so
/// a secret can never show as a plain value.
#[diagnostic::on_unimplemented(
    message = "`{Self}` has no row view",
    label = "not viewable",
    note = "declare a secret entity field as `SecretField<T>` or `Option<SecretField<T>>`"
)]
// v2-guard: law-trait
pub trait Shown<const SECRET: bool>: FieldType {
    type View;

    fn show(slot: Option<&DisclosedField>, field: &'static str) -> Result<Self::View, Error>;
}

impl<T: FieldType> Shown<false> for T {
    type View = T;

    fn show(slot: Option<&DisclosedField>, field: &'static str) -> Result<T, Error> {
        match slot {
            None => T::read_slot(None, field),
            Some(DisclosedField::Value(value)) => {
                T::read_slot(Some(value), field).map_err(|error| error.for_field(field))
            }
            Some(
                DisclosedField::Withheld
                | DisclosedField::Redacted(_)
                | DisclosedField::Revealable(_),
            ) => Err(Error::Withheld { field }),
        }
    }
}

impl<T: FieldType + WorthBinaryValue> Shown<true> for SecretField<T> {
    type View = Sealed<T>;

    fn show(slot: Option<&DisclosedField>, field: &'static str) -> Result<Sealed<T>, Error> {
        Sealed::of(slot, field, false)
    }
}

impl<T: FieldType + WorthBinaryValue> Shown<true> for Option<SecretField<T>> {
    type View = Sealed<T>;

    fn show(slot: Option<&DisclosedField>, field: &'static str) -> Result<Sealed<T>, Error> {
        Sealed::of(slot, field, true)
    }
}

/// The disclosed slots of one row of an entity, read field by field into
/// its view.
pub struct ViewSlots<'a> {
    row: &'static str,
    fields: &'static [FieldDecl],
    slots: &'a [Option<DisclosedField>],
}

/// Field `field`'s disclosed slot as type `T`: present, absent, or
/// withheld, a secret's envelope or summary never becoming a value.
#[doc(hidden)]
pub fn disclosed_slot<T: FieldType>(
    slot: Option<&DisclosedField>,
    field: &'static str,
) -> Result<Disclosed<T>, Error> {
    Ok(match slot {
        None => Disclosed::Absent,
        Some(DisclosedField::Value(value)) => {
            Disclosed::Present(T::from_value(value).map_err(|error| error.for_field(field))?)
        }
        Some(
            DisclosedField::Withheld | DisclosedField::Redacted(_) | DisclosedField::Revealable(_),
        ) => Disclosed::Withheld,
    })
}

impl<'a> ViewSlots<'a> {
    /// Admits `slots` as a row of `R`: exactly one slot per field.
    pub fn admit<R: WorthRow>(slots: &'a [Option<DisclosedField>]) -> Result<Self, Error> {
        if slots.len() != R::FIELDS.len() {
            return Err(Error::Value(worth_value::Error::SchemaMismatch {
                field: R::ROW_NAME.to_owned(),
                reason: "row arity differs from the declared field count",
            }));
        }
        Ok(Self {
            row: R::ROW_NAME,
            fields: R::FIELDS,
            slots,
        })
    }

    /// Field `index` as type `T` shows it.
    pub fn shown<T: Shown<SECRET>, const SECRET: bool>(
        &self,
        index: usize,
    ) -> Result<T::View, Error> {
        let (slot, name) = self.slot(index);
        T::show(slot, name)
    }

    /// Field `index`, which the reader may be refused, as disclosed.
    pub fn disclosed<T: FieldType>(&self, index: usize) -> Result<Disclosed<T>, Error> {
        let (slot, name) = self.slot(index);
        disclosed_slot(slot, name)
    }

    fn slot(&self, index: usize) -> (Option<&'a DisclosedField>, &'static str) {
        let name = self.fields.get(index).map_or(self.row, FieldDecl::name);
        (self.slots.get(index).and_then(Option::as_ref), name)
    }
}
