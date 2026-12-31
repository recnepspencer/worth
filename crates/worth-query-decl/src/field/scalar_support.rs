//! Hidden marker traits backing `#[derive(WorthScalar)]`, dual-derive
//! conflict detection, and derived-struct traversal for program assembly.

use std::fmt;

use worth_value::TypeFingerprint;

use super::{__DerivedFieldMarker, BoundedString, InlineBytes};

/// Implemented by `#[derive(WorthEntity)]`, `#[derive(WorthBinaryValue)]`, and
/// `#[derive(WorthScalar)]` so deriving more than one role on the same struct
/// fails at compile time with `E0119`.
#[doc(hidden)]
// v2-guard: law-trait
pub trait __SingleWorthRole {}

/// Return type accepted by `#[derive(WorthScalar)]`'s `check = rule` function.
#[doc(hidden)]
// v2-guard: law-trait
pub trait __ScalarCheck {
    fn into_scalar_result(self, name: &'static str) -> Result<(), worth_value::Error>;
}

impl __ScalarCheck for bool {
    fn into_scalar_result(self, name: &'static str) -> Result<(), worth_value::Error> {
        if self {
            Ok(())
        } else {
            Err(worth_value::Error::NonCanonical { reason: name })
        }
    }
}

impl __ScalarCheck for Result<(), &'static str> {
    fn into_scalar_result(self, _name: &'static str) -> Result<(), worth_value::Error> {
        self.map_err(|reason| worth_value::Error::NonCanonical { reason })
    }
}

/// Backing storage allowed inside `#[derive(WorthScalar)]`: only
/// `BoundedString<N>` or `InlineBytes<N>`.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot back a `WorthScalar`",
    label = "expected `BoundedString<N>` or `InlineBytes<N>`",
    note = "wrap `BoundedString<N>` for validated text or `InlineBytes<N>` for validated inline bytes"
)]
// v2-guard: law-trait
pub trait __ScalarBacking: Sized {
    const MAX_BYTES: usize;
}

impl<const N: usize> __ScalarBacking for BoundedString<N> {
    const MAX_BYTES: usize = N;
}

impl<const N: usize> __ScalarBacking for InlineBytes<N> {
    const MAX_BYTES: usize = N;
}

/// Visits every `#[derive(WorthBinaryValue)]` struct fingerprint inside a field's type.
#[derive(Clone, Copy)]
pub(crate) struct StructVisitor {
    visit: fn(&mut dyn FnMut(TypeFingerprint)),
}

impl StructVisitor {
    pub(crate) const fn of<T: __DerivedFieldMarker>() -> Self {
        Self {
            visit: T::visit_derived_structs,
        }
    }

    pub(crate) fn visit(self, sink: &mut dyn FnMut(TypeFingerprint)) {
        (self.visit)(sink);
    }
}

impl PartialEq for StructVisitor {
    fn eq(&self, _other: &Self) -> bool {
        // `FieldDecl` compares `identity` for exact type equality.
        true
    }
}

impl Eq for StructVisitor {}

impl fmt::Debug for StructVisitor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("StructVisitor")
    }
}
