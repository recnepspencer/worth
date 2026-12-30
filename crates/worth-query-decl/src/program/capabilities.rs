//! The same tuple lookup that seals program membership proves each read.
//! A claimed position alone cannot satisfy a capability bound.
use super::listed::sealed::Lookup;
use crate::FieldId;
use std::marker::PhantomData;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Read {
    Field(FieldId),
}

// v2-guard: law-trait
pub trait WorthReadSet: 'static {
    #[doc(hidden)]
    type Permissions;
    const READS: &'static [Read];
}

#[doc(hidden)]
pub struct ReadSlot<E, const KIND: u8, const F: u16 = 0>(PhantomData<E>);

#[doc(hidden)]
// v2-guard: law-trait
pub trait ReadAt<Slot> {
    type At;
}

// v2-guard: law-trait
pub trait HasRead<Slot> {}
impl<C, Slot> HasRead<Slot> for C
where
    C: WorthReadSet + ReadAt<Slot>,
    C::Permissions: Lookup<C::At, Entry = Slot>,
{
}

#[diagnostic::on_unimplemented(message = "declare reads({E}::FIELD) for field {F} on {Self}")]
// v2-guard: law-trait
pub trait ReadsField<E, const F: u16>: HasRead<ReadSlot<E, 0, F>> {}
impl<C: HasRead<ReadSlot<E, 0, F>>, E, const F: u16> ReadsField<E, F> for C {}
