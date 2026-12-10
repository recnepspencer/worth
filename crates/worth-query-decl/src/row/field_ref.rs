//! Typed field coordinates: a field handle is typed by the row it belongs
//! to and the value it holds, so a field of one table can never address
//! another table's rows.

use std::fmt;
use std::marker::PhantomData;

use crate::field::{ElementKeys, FieldType, MultikeyField};
use crate::row::{FieldDecl, WorthRow};

/// Field `index` of row type `R`, holding a `T`. Each declared field gets
/// one as an associated constant (`Account::BALANCE`), so a field of one
/// table can never address another table's rows.
pub struct FieldRef<R, T> {
    index: u16,
    field: PhantomData<fn() -> (R, T)>,
}

impl<R: WorthRow, T: FieldType> FieldRef<R, T> {
    /// Refuses, at compile time when used in a constant, an index past `R`'s
    /// fields or a `T` other than the declared field's Rust type.
    pub const fn new(index: u16) -> Self {
        let declared = declared_field::<R>(index);
        assert!(
            declared.is_some(),
            "FieldRef index is past the row's declared fields"
        );
        assert!(
            matches!(declared, Some(field) if field.identity().wire_tag() == T::IDENTITY.wire_tag()),
            "FieldRef value type differs from the declared field type; use the generated field constant (e.g. `Account::BALANCE`)"
        );
        Self {
            index,
            field: PhantomData,
        }
    }

    pub const fn index(self) -> usize {
        widen_index(self.index)
    }

    /// The field's position as a declaration records it (an index key, a
    /// unique constraint), usable in constants.
    pub const fn position(self) -> u16 {
        self.index
    }

    pub const fn name(self) -> &'static str {
        // `new` refused an index past `R`'s fields, so the field exists.
        match declared_field::<R>(self.index) {
            Some(field) => field.name(),
            None => "",
        }
    }

    /// The untyped coordinate a declaration records (a memo footprint, an
    /// index key); reading still requires the typed handle.
    pub const fn id(self) -> FieldId {
        FieldId {
            row: R::NAME,
            index: self.index,
        }
    }
}

impl<R, T: MultikeyField> FieldRef<R, T> {
    /// How an `each` index over this collection field reads its element
    /// keys.
    pub const fn element_keys(self) -> ElementKeys {
        ElementKeys::of::<T>()
    }
}

impl<R, T> Clone for FieldRef<R, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<R, T> Copy for FieldRef<R, T> {}

impl<R: WorthRow, T: FieldType> fmt::Debug for FieldRef<R, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FieldRef({}.{})", R::NAME, self.name())
    }
}

/// The declared coordinate of a field: its row's name and position.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct FieldId {
    row: &'static str,
    index: u16,
}

impl FieldId {
    pub const fn row(self) -> &'static str {
        self.row
    }

    pub const fn index(self) -> usize {
        widen_index(self.index)
    }
}

/// Field `index` of row type `R`, when `R` declares that many fields.
const fn declared_field<R: WorthRow>(index: u16) -> Option<&'static FieldDecl> {
    match R::FIELDS.split_at_checked(widen_index(index)) {
        Some((_, [field, ..])) => Some(field),
        Some((_, [])) | None => None,
    }
}

/// `index` as a `usize`, in a constant where `usize::from` cannot be
/// called: its two little-endian bytes become the low bytes of the wider
/// value, which is the same zero-extension.
const fn widen_index(index: u16) -> usize {
    let [low, high] = index.to_le_bytes();
    let mut bytes = [0u8; size_of::<usize>()];
    let [first, second, ..] = &mut bytes;
    (*first, *second) = (low, high);
    usize::from_le_bytes(bytes)
}
