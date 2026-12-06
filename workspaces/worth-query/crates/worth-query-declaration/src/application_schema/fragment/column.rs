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
pub trait RecordColumnMember<const NAME: u128> {
    type Selector;
    /// The column's own key: the marker its operations' write capability
    /// names. Unlike `RecordSelection::WriteMarker` it carries no binding
    /// bounds, so an impl over it normalizes during coherence.
    type WriteMarker;
}

/// The name of a Rust field as a const argument (128-bit FNV-1a). Two fields
/// of one row that ever shared a name would be conflicting implementations.
#[doc(hidden)]
pub const fn column_member(field: &str) -> u128 {
    let bytes = field.as_bytes();
    let raw = bytes.len() > 2 && bytes[0] == b'r' && bytes[1] == b'#';
    let mut at = if raw { 2 } else { 0 };
    let mut name = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d_u128;
    while at < bytes.len() {
        name = (name ^ bytes[at] as u128).wrapping_mul(0x0100_0000_0000_0000_0000_013b);
        at += 1;
    }
    name
}

/// A zero-sized, nominal selector suitable for a row's associated constants.
pub struct Column<Key, WriteMarker = Key>(PhantomData<fn() -> (Key, WriteMarker)>);

impl<Key, Marker> Copy for Column<Key, Marker> {}
impl<Key, Marker> Clone for Column<Key, Marker> {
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

    /// Selects the same column through its record's write bundle.
    #[doc(hidden)]
    pub const fn for_record_write(self) -> Column<K, <K::Aspect as Aspect>::Row>
    where
        K: WritableRecordColumn,
    {
        Column(PhantomData)
    }
}

/// Implemented by the record derive for each scalar in its writable bundle.
#[doc(hidden)]
pub trait WritableRecordColumn: ColumnKey {}

impl<K: ColumnKey, Marker> Column<K, Marker>
where
    Bindings<K>: Scalar<K::Value> + Record<<K::Aspect as Aspect>::Row>,
{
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

impl<K: ColumnKey, Marker> super::field_selection::sealed::Sealed for Column<K, Marker> {}
impl<K: ColumnKey, Marker: 'static> RecordSelection for Column<K, Marker>
where
    Bindings<K>: Scalar<K::Value> + Record<<K::Aspect as Aspect>::Row>,
{
    type Fragment = K::Fragment;
    type Entity = K::Entity;
    type Aspect = K::Aspect;
    type Value = K::Value;
    type Binding = <Bindings<K> as Scalar<K::Value>>::Binding;
    type WriteMarker = Marker;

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
