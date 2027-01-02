//! Rows only settlement writes, identified by their key and authored witnesses.

use super::detail::DetailPayload;
use crate::decl::WorthEntity;
use crate::field::FieldType;
use crate::program::Settled;
use crate::row::WorthRow;
use crate::{decl::EntityDecl, field::FieldShape, EntityId, EntityRef, WorthBinaryValue};
use std::marker::PhantomData;
use worth_value::ColumnReader;
use worth_value::ColumnWriter;
use worth_value::Error as ValueError;
use worth_value::TypeFingerprint;
use worth_value::Value;
use worth_value::ValueKind;

/// Engine-supplied join fields. An undecided row retains every known key.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettledKey {
    /// The root and ordered steps identify a path. Its optional terminal
    /// field names the resolved inward target when one exists.
    Path { root: u16, terminal: Option<u16> },
    /// A pair is its two ends.
    Pair { left: u16, right: u16 },
}

/// The layout of a settled row, its key and its restricted field, if any.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SettledDecl {
    layout: EntityDecl,
    key: SettledKey,
    detail: Option<u16>,
}

impl SettledDecl {
    pub const fn path(layout: EntityDecl, root: u16, terminal: Option<u16>) -> Self {
        let key = SettledKey::Path { root, terminal };
        Self {
            layout,
            key,
            detail: None,
        }
    }
    pub const fn pair(layout: EntityDecl, left: u16, right: u16) -> Self {
        let key = SettledKey::Pair { left, right };
        Self {
            layout,
            key,
            detail: None,
        }
    }
    /// The one field computed from restricted inputs.
    pub const fn with_detail(self, field: u16) -> Self {
        Self {
            detail: Some(field),
            ..self
        }
    }

    pub const fn name(&self) -> &'static str {
        self.layout.name()
    }
    pub const fn layout(&self) -> &EntityDecl {
        &self.layout
    }
    pub const fn key(&self) -> SettledKey {
        self.key
    }
    pub const fn detail(&self) -> Option<u16> {
        self.detail
    }
    /// The gap posting for an engine-supplied key field.
    pub fn side(&self, field: u16) -> Option<u16> {
        match self.key {
            SettledKey::Path { root, .. } if field == root => Some(0),
            SettledKey::Path { terminal, .. } => (terminal == Some(field)).then_some(1),
            SettledKey::Pair { left, .. } if field == left => Some(0),
            SettledKey::Pair { right, .. } => (field == right).then_some(1),
        }
    }
}

/// Only settlement may write rows of this kind.
// v2-guard: law-trait
pub trait WorthSettledRow: WorthRow<Kind = Settled> {
    const SETTLED: SettledDecl;
    type Key: Clone + Ord + 'static;
    type Open: WorthBinaryValue + Eq + 'static;
    type Detail: DetailPayload;
    fn open_slots(open: Self::Open) -> Result<Vec<Option<worth_value::Value>>, crate::Error>;
}

/// A disclosed settlement identity. A witness change replaces it.
pub struct SettledRef<R: WorthSettledRow>(EntityId, PhantomData<fn() -> R>);

impl<R: WorthSettledRow> SettledRef<R> {
    pub fn disclosed(row: &worth_authz::DisclosedRow) -> Result<Self, crate::Error> {
        let id = row.row().entity();
        let expected = R::SETTLED.layout.table();
        if id.table() != expected {
            return Err(crate::Error::WrongTable {
                entity: R::ROW_NAME,
                expected,
                found: id.table(),
            });
        }
        Ok(Self(id, PhantomData))
    }
    /// A stored reference, or a row the engine handed over.
    fn admitted(id: EntityId) -> Option<Self> {
        (id.table() == R::SETTLED.layout.table()).then_some(Self(id, PhantomData))
    }
    pub const fn id(self) -> EntityId {
        self.0
    }
}
impl<R: WorthSettledRow> Copy for SettledRef<R> {}
impl<R: WorthSettledRow> Clone for SettledRef<R> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<R: WorthSettledRow> PartialEq for SettledRef<R> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}
impl<R: WorthSettledRow> Eq for SettledRef<R> {}
impl<R: WorthSettledRow> Ord for SettledRef<R> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.cmp(&other.0)
    }
}
impl<R: WorthSettledRow> PartialOrd for SettledRef<R> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl<R: WorthSettledRow> std::fmt::Debug for SettledRef<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SettledRef<{}>({:?})", R::ROW_NAME, self.0)
    }
}

impl<R: WorthSettledRow> WorthBinaryValue for SettledRef<R> {
    const FINGERPRINT: TypeFingerprint = crate::field::reference_identity(R::ROW_NAME);
    const MIN_WIRE_BYTES: usize = EntityId::MIN_WIRE_BYTES;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        out.write(&self.0)
    }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        Self::admitted(input.read()?).ok_or(ValueError::NonCanonical {
            reason: "a settled reference names a row of another table",
        })
    }
}

impl<R> crate::field::__DerivedFieldMarker for SettledRef<R>
where
    R: WorthSettledRow,
{
    type Storage = crate::field::__DerivedSlot;
    const CONTENT: crate::field::__DerivedLayout =
        crate::field::__DerivedLayout::new(worth_value::References::Entities);
}
impl<R: WorthSettledRow> worth_value::OrderedKey for SettledRef<R> {
    fn encode_key(&self, out: &mut worth_value::KeyWriter) {
        out.write(&self.0);
    }

    fn decode_key(input: &mut worth_value::KeyReader<'_>) -> Result<Self, ValueError> {
        let id: EntityId = input.read()?;
        Self::admitted(id).ok_or(ValueError::NonCanonical {
            reason: "a settled reference names a row of another table",
        })
    }
}

impl<R: WorthSettledRow> crate::probe::KeyDomain for SettledRef<R> {}

impl<R: WorthSettledRow> FieldType for SettledRef<R> {
    const REFERENCE_TARGET: Option<std::any::TypeId> = Some(std::any::TypeId::of::<R>());
    const SHAPE: FieldShape = FieldShape::stored(ValueKind::Entity)
        .keyed()
        .key_domain()
        .referencing(R::ROW_NAME);
    const IDENTITY: TypeFingerprint = Self::FINGERPRINT;

    fn to_value(self) -> Result<Value, crate::Error> {
        Ok(Value::Entity(self.0))
    }
    fn from_value(value: &Value) -> Result<Self, crate::Error> {
        let Value::Entity(id) = value else {
            return Err(crate::field::kind_mismatch(ValueKind::Entity, value));
        };
        Self::admitted(*id).ok_or(crate::Error::WrongTable {
            entity: R::ROW_NAME,
            expected: R::SETTLED.layout.table(),
            found: id.table(),
        })
    }
}

mod sealed {
    use super::*;
    // v2-guard: law-trait
    pub trait Reference<R> {
        const ROW: EntityDecl;
        type Handle: FieldType + Copy + Ord + Send + Sync + 'static;
    }
    impl<E: WorthEntity> Reference<E> for () {
        const ROW: EntityDecl = E::ENTITY;
        type Handle = EntityRef<E>;
    }
    impl<R: WorthSettledRow> Reference<R> for Settled {
        const ROW: EntityDecl = *R::SETTLED.layout();
        type Handle = SettledRef<R>;
    }
    // v2-guard: law-trait
    pub trait End {}
    impl<R: WorthRow> End for R where R::Kind: Reference<R> {}
}

/// The row kind fixes the only handle an end may use.
// v2-guard: law-trait
pub trait JoinEnd: WorthRow + sealed::End {
    const END: EntityDecl;
    type Ref: FieldType + Copy + Ord + Send + Sync + 'static;
}
impl<R: WorthRow> JoinEnd for R
where
    R::Kind: sealed::Reference<R>,
{
    const END: EntityDecl = <R::Kind as sealed::Reference<R>>::ROW;
    type Ref = <R::Kind as sealed::Reference<R>>::Handle;
}

/// A producer whose undecided rows stay visible as gaps, with its refusal.
// v2-guard: law-trait
pub trait WitnessedProducer: 'static {
    const NAME: &'static str;
    /// Why the callback leaves a row undecided.
    type Refusal: crate::refusal::ProducerRefusal;
}

pub type EndRef<E> = <E as JoinEnd>::Ref;
pub type OpenOf<R> = <R as WorthSettledRow>::Open;
pub type DetailOf<R> = <<R as WorthSettledRow>::Detail as DetailPayload>::Computed;
pub type DetailRefusalOf<R> = <<R as WorthSettledRow>::Detail as DetailPayload>::Refusal;
