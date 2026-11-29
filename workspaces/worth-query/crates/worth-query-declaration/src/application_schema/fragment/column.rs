//! Nominal authoring selectors lower into the existing installed column lookup.
use super::{Aspect, Entity, FieldSelection, Fragment, In, Record, RecordSelection, Scalar};
use crate::application_schema::{
    ApplicationFieldBindingRecipe, ApplicationOwnedChildKey,
    ApplicationSchemaDeclarationDenial as Denial,
};
use std::marker::PhantomData;

/// One scalar column of an aspect. Define a distinct marker for each column.
/// The installed fragment verifies the path and codec before use.
pub trait ColumnKey: 'static {
    type Fragment: Fragment;
    type Entity: Entity;
    type Aspect: Aspect;
    type Value: 'static;
    const PATH: &'static str;
}

/// Resolves the type of a generated row column after the row is imported or renamed.
#[doc(hidden)]
pub trait RecordColumnMember<Name> {
    type Selector;
}

/// One byte of a Rust field name, followed by its remaining bytes.
#[doc(hidden)]
pub struct ColumnMemberByte<const BYTE: u8, Tail>(PhantomData<fn() -> Tail>);

/// A zero-sized, nominal selector suitable for a row's associated constants.
pub struct Column<Key>(PhantomData<fn() -> Key>);

impl<Key> Copy for Column<Key> {}
impl<Key> Clone for Column<Key> {
    fn clone(&self) -> Self {
        *self
    }
}

type Bindings<K> = <<K as ColumnKey>::Fragment as Fragment>::Bindings;
type Selection<K> = FieldSelection<
    <K as ColumnKey>::Fragment,
    <K as ColumnKey>::Entity,
    <K as ColumnKey>::Aspect,
    <K as ColumnKey>::Value,
>;

impl<K: ColumnKey> Column<K>
where
    Bindings<K>: Scalar<K::Value> + Record<<K::Aspect as Aspect>::Row>,
{
    /// Proves the same fragment membership as a path-based selection.
    pub const fn new<EP, AP>() -> Self
    where
        K::Aspect: In<<K::Fragment as Fragment>::Members, (EP, AP), (K::Fragment, K::Entity)>,
    {
        Self(PhantomData)
    }

    /// Selects this column as an owned relation's child key.
    pub const fn owned_child_key(self) -> ApplicationOwnedChildKey {
        ApplicationOwnedChildKey::new(
            <K::Entity as Entity>::NAME,
            super::native_aspect_key::<K::Entity, K::Aspect>(),
            K::PATH,
        )
    }

    fn selection(self) -> Selection<K> {
        Selection::<K>::from_proven_path(K::PATH)
    }
}

impl<K: ColumnKey> super::field_selection::sealed::Sealed for Column<K> {}
impl<K: ColumnKey> RecordSelection for Column<K>
where
    Bindings<K>: Scalar<K::Value> + Record<<K::Aspect as Aspect>::Row>,
{
    type Fragment = K::Fragment;
    type Entity = K::Entity;
    type Aspect = K::Aspect;
    type Value = K::Value;
    type Binding = <Bindings<K> as Scalar<K::Value>>::Binding;
    type WriteMarker = K;

    fn checked(self) -> Result<super::RecordField<K::Entity, K::Aspect, K::Value>, Denial> {
        self.selection().resolve()
    }
    fn identity(self) -> super::ColumnIdentity {
        self.selection().identity()
    }
    fn entity(self) -> &'static str {
        K::Entity::NAME
    }
    fn field(self) -> &'static str {
        K::PATH
    }
    fn aspect(self) -> &'static str {
        self.selection().aspect()
    }
    fn expected_recipe(self) -> ApplicationFieldBindingRecipe {
        self.selection().binding_recipe()
    }
}

/// A zero-sized selector for one optional nested record.
pub struct OptionalRecordColumn<Key>(PhantomData<fn() -> Key>);

impl<K> Copy for OptionalRecordColumn<K> {}
impl<K> Clone for OptionalRecordColumn<K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K: ColumnKey> OptionalRecordColumn<K>
where
    Bindings<K>: Record<K::Value> + Record<<K::Aspect as Aspect>::Row>,
{
    #[doc(hidden)]
    pub const fn new<EP, AP>() -> Self
    where
        K::Aspect: In<<K::Fragment as Fragment>::Members, (EP, AP), (K::Fragment, K::Entity)>,
    {
        Self(PhantomData)
    }
}
