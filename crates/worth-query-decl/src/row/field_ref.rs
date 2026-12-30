//! Typed field coordinates: a field handle is typed by the row it belongs
//! to and the value it holds, so a field of one table can never address
//! another table's rows.

use std::fmt;
use std::marker::PhantomData;

use crate::field::{ElementKeys, FieldType, MultikeyField};
use crate::row::{FieldDecl, WorthRow};

/// The position of a field handle that names no one declared field in its
/// type: it may be passed wherever a field is read, but never written
/// through a field-scoped action.
pub const UNPLACED: u16 = u16::MAX;

/// Field `index` of row type `R`, holding a `T`, at declared position `F`.
/// Each declared field gets one as an associated constant
/// (`Account::BALANCE`), its position in its type, so a field of one table
/// can never address another table's rows and an action declaring
/// `writes(Account::LABEL)` writes no other field.
pub struct FieldRef<R, T, const F: u16 = UNPLACED> {
    index: u16,
    field: PhantomData<fn() -> (R, T)>,
}

impl<R: WorthRow, T: FieldType, const F: u16> FieldRef<R, T, F> {
    /// Refuses, at compile time when used in a constant, an index past `R`'s
    /// fields, a `T` other than the declared field's Rust type, or a
    /// placed position other than `index`.
    pub const fn new(index: u16) -> Self {
        assert!(
            F == UNPLACED || F == index,
            "FieldRef position differs from its index; use the generated field constant"
        );
        let declared = declared_field::<R>(index);
        assert!(
            declared.is_some(),
            "FieldRef index is past the row's declared fields"
        );
        assert!(
            matches!(declared, Some(field) if field.identity().identity_tag() == T::IDENTITY.identity_tag()),
            "FieldRef value type differs from the declared field type; use the generated field constant (e.g. `Account::BALANCE`)"
        );
        Self {
            index,
            field: PhantomData,
        }
    }

    #[doc(hidden)]
    pub const fn group_position(self) -> u16 {
        if let Some(field) = declared_field::<R>(self.index) {
            let shape = field.shape();
            assert!(
                matches!(shape.policy(), crate::FieldPolicy::Open),
                "a group key must be open"
            );
            assert!(!shape.is_optional(), "a group key must be non-optional");
            assert!(
                shape.is_key() && shape.kind().is_ordered(),
                "a group key must be ordered"
            );
        }
        self.index
    }

    /// The derive supplies the path's owner explicitly. An associated
    /// constant borrowed from another row cannot grant that row's slot.
    #[doc(hidden)]
    pub const fn __producer_id(self, settled: bool, evaluates: bool) -> FieldId {
        assert!(
            F != UNPLACED,
            "use a placed field constant in producer reads"
        );
        if let Some(field) = declared_field::<R>(F) {
            assert!(
                !settled || !matches!(field.shape().policy(), crate::FieldPolicy::Secret),
                "a secret field cannot feed a settled producer"
            );
            assert!(
                !evaluates || field.formula().is_some(),
                "evaluates requires a FormulaField"
            );
        }
        self.id()
    }

    #[doc(hidden)]
    pub const fn fold_input(self) -> usize {
        if let Some(field) = declared_field::<R>(self.index) {
            field.admit_fold_input();
        }
        self.index()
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

    /// The same field with its position forgotten, to keep handles of
    /// different fields side by side: it still reads its field, but only an
    /// action writing the whole row may write through it.
    pub const fn unplaced(self) -> FieldRef<R, T> {
        FieldRef {
            index: self.index,
            field: PhantomData,
        }
    }

    /// The untyped coordinate a declaration records (a memo footprint, an
    /// index key); reading still requires the typed handle.
    pub const fn id(self) -> FieldId {
        FieldId::new(R::ROW_NAME, self.index)
    }
}

impl<R, T: MultikeyField, const F: u16> FieldRef<R, T, F> {
    /// How an `each` index over this collection field reads its element
    /// keys.
    pub const fn element_keys(self) -> ElementKeys {
        ElementKeys::of::<T>()
    }
}

impl<R, T, const F: u16> Clone for FieldRef<R, T, F> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<R, T, const F: u16> Copy for FieldRef<R, T, F> {}

impl<R: WorthRow, T: FieldType, const F: u16> fmt::Debug for FieldRef<R, T, F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FieldRef({}.{})", R::ROW_NAME, self.name())
    }
}

/// The declared coordinate of a field: its row's name and position.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct FieldId {
    row: &'static str,
    index: u16,
}

impl FieldId {
    /// An untyped coordinate, as recorded by a schema registry.
    pub const fn new(row: &'static str, index: u16) -> Self {
        Self { row, index }
    }

    pub const fn row(self) -> &'static str {
        self.row
    }

    pub const fn index(self) -> usize {
        widen_index(self.index)
    }
}

/// Field `index` of row type `R`, when `R` declares that many fields.
pub(crate) const fn declared_field<R: WorthRow>(index: u16) -> Option<&'static FieldDecl> {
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

mod sealed {
    // v2-guard: law-trait
    pub trait Handle<R> {}
    impl<R, T, const I: u16> Handle<R> for super::FieldRef<R, T, I> {}
}

/// A field handle of one row, retaining its value type across positions.
// v2-guard: law-trait
pub trait RowField<R>: sealed::Handle<R> {
    type Value: FieldType;
    fn field_id(self) -> FieldId;
}

impl<R: WorthRow, T: FieldType, const I: u16> RowField<R> for FieldRef<R, T, I> {
    type Value = T;

    fn field_id(self) -> FieldId {
        self.id()
    }
}
