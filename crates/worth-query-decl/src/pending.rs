//! Pending rows contain typed addresses, never placeholder entity ids.
use crate::{
    __Emission, ClassChild, Emitted, EntityId, EntityRef, Error, FieldRef, FieldType, Openness,
    Value, WorthEntity, WorthKey, WorthProducer, WorthRelation, WorthRow,
};
use std::{marker::PhantomData, sync::Arc};
use worth_value::InlineBytes;

pub enum OwnerKeyed {}
pub enum SubjectKeyed {}
mod sealed {
    // v2-guard: law-trait
    pub trait Reach {}
    // v2-guard: law-trait
    pub trait Pending {}
}
impl sealed::Reach for OwnerKeyed {}
impl sealed::Reach for SubjectKeyed {}
// v2-guard: law-trait
pub trait KeyReach: sealed::Reach {
    const OWNER_WIDE: bool;
}
impl KeyReach for OwnerKeyed {
    const OWNER_WIDE: bool = true;
}
impl KeyReach for SubjectKeyed {
    const OWNER_WIDE: bool = false;
}

// v2-guard: law-trait
pub trait EmittedEntity: WorthEntity<Origin = Emitted> + ClassChild {
    type Key: WorthKey;
    type Reach: KeyReach;
    type New: PendingRow<Entity = Self>;
}
pub type New<E> = <E as EmittedEntity>::New;

#[diagnostic::on_unimplemented(
    message = "declare targets({E}) on producer {Self} to request this emitted key"
)]
// v2-guard: law-trait
pub trait Targets<E>: WorthProducer {}

// A relation's source already lists every bound field. Resolve the marker
// at compile time even when the two derives live in separate modules.
#[doc(hidden)]
pub const fn __unbound(mut fields: &[crate::FieldDecl], name: &str) -> bool {
    while let [field, rest @ ..] = fields {
        if let Some(link) = field.linked_relation()
            && same_name(link.as_bytes(), name.as_bytes())
        {
            return false;
        }
        fields = rest;
    }
    true
}
const fn same_name(mut a: &[u8], mut b: &[u8]) -> bool {
    while let ([x, xs @ ..], [y, ys @ ..]) = (a, b) {
        if *x != *y {
            return false;
        }
        a = xs;
        b = ys;
    }
    a.is_empty() && b.is_empty()
}
// v2-guard: law-trait
pub trait UnboundRelation: WorthRelation + __Emission<Allowed = Openness<true>> {}
impl<R: WorthRelation + __Emission<Allowed = Openness<true>>> UnboundRelation for R {}

pub struct Slot<E: EmittedEntity> {
    key: E::Key,
    address: Target<E>,
}
impl<E: EmittedEntity> Slot<E> {
    #[doc(hidden)]
    pub fn __new(key: E::Key, address: Target<E>) -> Self {
        Self { key, address }
    }
    pub fn key(&self) -> &E::Key {
        &self.key
    }
    #[doc(hidden)]
    pub fn __address(self, batch: &Arc<()>) -> Option<InlineBytes> {
        Arc::ptr_eq(batch, &self.address.batch).then_some(self.address.key)
    }
}
impl<E: EmittedEntity> Clone for Slot<E> {
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            address: self.address.clone(),
        }
    }
}
pub struct Target<E: EmittedEntity> {
    key: InlineBytes,
    batch: Arc<()>,
    entity: PhantomData<fn() -> E>,
}
impl<E: EmittedEntity> Target<E> {
    #[doc(hidden)]
    pub fn __new(key: InlineBytes, batch: Arc<()>) -> Self {
        Self {
            key,
            batch,
            entity: PhantomData,
        }
    }
}
impl<E: EmittedEntity> Clone for Target<E> {
    fn clone(&self) -> Self {
        Self::__new(self.key.clone(), self.batch.clone())
    }
}
pub struct Endpoint<E: WorthEntity> {
    value: PendingValue,
    entity: PhantomData<fn() -> E>,
}
impl<E: WorthEntity> Endpoint<E> {
    #[doc(hidden)]
    pub fn __value(self) -> PendingValue {
        self.value
    }
}
impl<E: EmittedEntity> From<Slot<E>> for Endpoint<E> {
    fn from(slot: Slot<E>) -> Self {
        Self {
            value: PendingValue::Local(LocalAddress {
                key: slot.address.key,
                batch: slot.address.batch,
                table: E::ENTITY.table(),
            }),
            entity: PhantomData,
        }
    }
}
impl<E: EmittedEntity> From<Target<E>> for Endpoint<E> {
    fn from(target: Target<E>) -> Self {
        Self {
            value: PendingValue::Requested(LocalAddress {
                key: target.key,
                batch: target.batch,
                table: E::ENTITY.table(),
            }),
            entity: PhantomData,
        }
    }
}
impl<E: WorthEntity> From<EntityRef<E>> for Endpoint<E> {
    fn from(id: EntityRef<E>) -> Self {
        Self {
            value: PendingValue::Live(E::ROW_NAME, id.id()),
            entity: PhantomData,
        }
    }
}
#[doc(hidden)]
pub enum PendingValue {
    Field(Option<Value>),
    Local(LocalAddress),
    Requested(LocalAddress),
    Live(&'static str, EntityId),
}
#[doc(hidden)]
// v2-guard: law-trait
pub trait __LinkField: FieldType {
    type Input;
    fn endpoint(input: Self::Input) -> PendingValue;
}
impl<E: WorthEntity> __LinkField for EntityRef<E> {
    type Input = Endpoint<E>;
    fn endpoint(input: Self::Input) -> PendingValue {
        input.value
    }
}
impl<E: WorthEntity> __LinkField for Option<EntityRef<E>> {
    type Input = Option<Endpoint<E>>;
    fn endpoint(input: Self::Input) -> PendingValue {
        input.map_or(PendingValue::Field(None), Endpoint::__value)
    }
}

/// Only the entity's associated input can lower a row for it.
#[doc(hidden)]
// v2-guard: law-trait
pub trait __LowerRow: Sized {
    type Row: EmittedEntity<New = Self>;
    fn lower(self, sink: &mut RowSink<Self::Row>) -> Result<(), Error>;
}
impl<N: __LowerRow> sealed::Pending for N {}
// v2-guard: law-trait
pub trait PendingRow: sealed::Pending + Sized {
    type Entity: EmittedEntity<New = Self>;
    #[doc(hidden)]
    fn __slots(self, owner: EntityId) -> Result<Vec<Option<PendingValue>>, Error>;
}
impl<N: __LowerRow> PendingRow for N {
    type Entity = N::Row;
    fn __slots(self, owner: EntityId) -> Result<Vec<Option<PendingValue>>, Error> {
        let mut sink = RowSink::<N::Row> {
            owner,
            slots: Vec::with_capacity(N::Row::FIELDS.len()),
            entity: PhantomData,
        };
        self.lower(&mut sink)?;
        sink.skip_computed();
        if sink.slots.len() != N::Row::FIELDS.len() {
            return Err(Error::invalid(N::Row::ROW_NAME, "incomplete pending row"));
        }
        Ok(sink.slots)
    }
}
pub struct RowSink<E: EmittedEntity> {
    owner: EntityId,
    slots: Vec<Option<PendingValue>>,
    entity: PhantomData<fn() -> E>,
}
impl<E: EmittedEntity> RowSink<E> {
    fn skip_computed(&mut self) {
        while let Some(field) = E::FIELDS.get(self.slots.len()) {
            if self.slots.len() == usize::from(E::VIA) {
                self.slots
                    .push(Some(PendingValue::Field(Some(Value::Entity(self.owner)))));
            } else if field.is_derived() {
                self.slots.push(None);
            } else {
                break;
            }
        }
    }
    fn push<T: FieldType, const I: u16>(
        &mut self,
        field: FieldRef<E, T, I>,
        value: PendingValue,
        linked: bool,
    ) -> Result<(), Error> {
        self.skip_computed();
        if field.index() != self.slots.len()
            || !E::FIELDS.get(field.index()).is_some_and(|f| {
                f.identity() == T::IDENTITY && f.linked_relation().is_some() == linked
            })
        {
            return Err(Error::invalid(E::ROW_NAME, "wrong pending row slot"));
        }
        self.slots.push(Some(value));
        Ok(())
    }
    #[doc(hidden)]
    pub fn field<T: FieldType, const I: u16>(
        &mut self,
        field: FieldRef<E, T, I>,
        value: T,
    ) -> Result<(), Error> {
        self.push(field, PendingValue::Field(value.write_slot()?), false)
    }
    #[doc(hidden)]
    pub fn link<T: __LinkField, const I: u16>(
        &mut self,
        field: FieldRef<E, T, I>,
        value: T::Input,
    ) -> Result<(), Error> {
        self.push(field, T::endpoint(value), true)
    }
}

/// A callback may pass an address on, but cannot extract the batch token.
#[doc(hidden)]
pub struct LocalAddress {
    key: InlineBytes,
    batch: Arc<()>,
    table: crate::TableId,
}
impl LocalAddress {
    pub fn __address(&self, batch: &Arc<()>) -> Option<(crate::TableId, InlineBytes)> {
        Arc::ptr_eq(batch, &self.batch).then(|| (self.table, self.key.clone()))
    }
}
