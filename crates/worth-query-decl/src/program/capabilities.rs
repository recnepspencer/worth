//! The same tuple lookup that seals program membership proves each read.
//! A claimed position alone cannot satisfy a capability bound.
use super::listed::sealed::Lookup;
use crate::{Read, WorthProducer, WorthRecipe, WorthRow, WorthSubject};
use std::marker::PhantomData;

// v2-guard: law-trait
pub trait WorthReadSet: 'static {
    #[doc(hidden)]
    type Permissions;
    #[doc(hidden)]
    const FIELDS: &'static [crate::row::FieldId] = &[];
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

/// Only a settled producer has a subject: an entity, a group or a
/// component. The registration door is fixed by its emission list.
#[diagnostic::on_unimplemented(
    note = "WorthRecipe declarations belong in recipes:; list only settled producers in producers:"
)]
// v2-guard: law-trait
pub trait SettledProducer: WorthProducer + WorthReadSet {
    type Subject: WorthSubject;
    type Door;
    type Footprint;
}
/// A settled producer whose output is evidence for or against one subject.
// v2-guard: law-trait
pub trait WorthCheck:
    SettledProducer<
    Door = Scalar,
    Output = crate::Verdict<Self::Pass, <Self as WorthProducer>::Refusal>,
>
{
    type Pass: worth_value::WorthBinaryValue + 'static;
}
pub enum Scalar {}
pub enum RowWriter {}

#[diagnostic::on_unimplemented(message = "declare reads({E}::FIELD) on {Self} for position {F}")]
// v2-guard: law-trait
pub trait ReadsField<E, const F: u16>: HasRead<ReadSlot<E, 0, F>> {}
impl<C: HasRead<ReadSlot<E, 0, F>>, E, const F: u16> ReadsField<E, F> for C {}

#[diagnostic::on_unimplemented(
    message = "declare evaluates({E}::FIELD) on {Self} for position {F}"
)]
// v2-guard: law-trait
pub trait EvaluatesField<E, const F: u16>: HasRead<ReadSlot<E, 1, F>> {}
impl<C: HasRead<ReadSlot<E, 1, F>>, E, const F: u16> EvaluatesField<E, F> for C {}

#[diagnostic::on_unimplemented(message = "declare outgoing({R}) on {Self}")]
// v2-guard: law-trait
pub trait ReadsOutgoing<R>: HasRead<ReadSlot<R, 2>> {}
impl<C: HasRead<ReadSlot<R, 2>>, R> ReadsOutgoing<R> for C {}

#[diagnostic::on_unimplemented(message = "declare incoming({R}) on {Self}")]
// v2-guard: law-trait
pub trait ReadsIncoming<R>: HasRead<ReadSlot<R, 3>> {}
impl<C: HasRead<ReadSlot<R, 3>>, R> ReadsIncoming<R> for C {}

#[diagnostic::on_unimplemented(message = "declare uses({P}) on {Self}")]
// v2-guard: law-trait
pub trait Uses<P>: HasRead<ReadSlot<P, 4>> {}
impl<C: HasRead<ReadSlot<P, 4>>, P> Uses<P> for C {}

#[diagnostic::on_unimplemented(message = "declare probes({I}) on {Self}")]
// v2-guard: law-trait
pub trait Probes<I>: HasRead<ReadSlot<I, 5>> {}
impl<C: HasRead<ReadSlot<I, 5>>, I> Probes<I> for C {}

#[diagnostic::on_unimplemented(message = "declare names({S}) on {Self}")]
// v2-guard: law-trait
pub trait ReadsNames<S>: HasRead<ReadSlot<S, 6>> {}
impl<C: HasRead<ReadSlot<S, 6>>, S> ReadsNames<S> for C {}

#[diagnostic::on_unimplemented(message = "declare linked({L}) on {Self}")]
// v2-guard: law-trait
pub trait ReadsLinked<L, const F: u16 = 0>: HasRead<ReadSlot<L, 7, F>> {}
impl<C: HasRead<ReadSlot<L, 7, F>>, L, const F: u16> ReadsLinked<L, F> for C {}

#[diagnostic::on_unimplemented(
    message = "declare reads_earlier({E}::FIELD) on {Self} for position {F}"
)]
// v2-guard: law-trait
pub trait ReadsEarlierField<E, const F: u16>: HasRead<ReadSlot<E, 8, F>> {}
impl<C: HasRead<ReadSlot<E, 8, F>>, E, const F: u16> ReadsEarlierField<E, F> for C {}

#[diagnostic::on_unimplemented(message = "declare uses_earlier({P}) on {Self}")]
// v2-guard: law-trait
pub trait UsesEarlier<P>: HasRead<ReadSlot<P, 9>> {}
impl<C: HasRead<ReadSlot<P, 9>>, P> UsesEarlier<P> for C {}

#[diagnostic::on_unimplemented(message = "declare probes_earlier({I}) on {Self}")]
// v2-guard: law-trait
pub trait ProbesEarlier<I>: HasRead<ReadSlot<I, 10>> {}
impl<C: HasRead<ReadSlot<I, 10>>, I> ProbesEarlier<I> for C {}

#[diagnostic::on_unimplemented(
    message = "declare departing({E}::FIELD) on {Self} for position {F}"
)]
// v2-guard: law-trait
pub trait ReadsDeparting<E, const F: u16>: HasRead<ReadSlot<E, 11, F>> {}
impl<C: HasRead<ReadSlot<E, 11, F>>, E, const F: u16> ReadsDeparting<E, F> for C {}

#[diagnostic::on_unimplemented(message = "declare predecessor({R}) on {Self}")]
// v2-guard: law-trait
pub trait ReadsPredecessor<R>: HasRead<ReadSlot<R, 12>> {}
impl<C: HasRead<ReadSlot<R, 12>>, R> ReadsPredecessor<R> for C {}

#[diagnostic::on_unimplemented(message = "declare disputes({S}) on {Self}")]
// v2-guard: law-trait
pub trait Disputes<S>: HasRead<ReadSlot<S, 13>> {}
impl<C: HasRead<ReadSlot<S, 13>>, S> Disputes<S> for C {}

#[diagnostic::on_unimplemented(message = "declare reaches({R}) on {Self}")]
// v2-guard: law-trait
pub trait Reaches<R>: HasRead<ReadSlot<R, 14>> {}
impl<C: HasRead<ReadSlot<R, 14>>, R> Reaches<R> for C {}

#[diagnostic::on_unimplemented(message = "declare includes({S}) on {Self}")]
// v2-guard: law-trait
pub trait Includes<S>: HasRead<ReadSlot<S, 15>> {}
impl<C: HasRead<ReadSlot<S, 15>>, S> Includes<S> for C {}

#[diagnostic::on_unimplemented(message = "declare rank and owner on {Self}")]
// v2-guard: law-trait
pub trait Ranked: HasRead<ReadSlot<(), 16>> {}
impl<C: HasRead<ReadSlot<(), 16>>> Ranked for C {}

#[diagnostic::on_unimplemented(message = "declare targets({E}) on {Self}")]
// v2-guard: law-trait
pub trait Targets<E>: HasRead<ReadSlot<E, 17>> {}
impl<C: HasRead<ReadSlot<E, 17>>, E> Targets<E> for C {}

#[diagnostic::on_unimplemented(message = "declare departing({E}) on {Self}")]
// v2-guard: law-trait
pub trait Departures<E>: HasRead<ReadSlot<E, 18>> {}
impl<C: HasRead<ReadSlot<E, 18>>, E> Departures<E> for C {}

/// A pair detail borrows just the field positions of its named read set.
/// In ordinary scopes the same set also authorizes presence checks.
pub struct WitnessFields<S>(PhantomData<S>);

impl<S: WorthReadSet> WorthReadSet for WitnessFields<S> {
    type Permissions = S::Permissions;
    const FIELDS: &'static [crate::row::FieldId] = S::FIELDS;
    const READS: &'static [Read] = S::READS;
}

impl<S, E, const F: u16> ReadAt<ReadSlot<E, 0, F>> for WitnessFields<S>
where
    S: ReadAt<ReadSlot<E, 0, F>>,
{
    type At = S::At;
}

impl WorthReadSet for () {
    type Permissions = ();
    const READS: &'static [Read] = &[];
}

#[diagnostic::on_unimplemented(
    message = "{Self} cannot check presence. Only ordinary reads({E}::FIELD) grant exists"
)]
// v2-guard: law-trait
pub trait ReadsPresence<E>: HasRead<ReadSlot<E, 19>> {}
impl<C: HasRead<ReadSlot<E, 19>>, E> ReadsPresence<E> for C {}

#[diagnostic::on_unimplemented(
    message = "declare reads_earlier({E}::FIELD) on {Self} for presence"
)]
// v2-guard: law-trait
pub trait EarlierPresence<E>: HasRead<ReadSlot<E, 20>> {}
impl<C: HasRead<ReadSlot<E, 20>>, E> EarlierPresence<E> for C {}

#[diagnostic::on_unimplemented(message = "declare reductions({R}) on {Self}")]
// v2-guard: law-trait
pub trait ReadsReduction<R>: HasRead<ReadSlot<R, 21>> {}
impl<C: HasRead<ReadSlot<R, 21>>, R> ReadsReduction<R> for C {}

#[diagnostic::on_unimplemented(message = "declare folds({F}) on {Self}")]
// v2-guard: law-trait
pub trait ReadsFold<F>: HasRead<ReadSlot<F, 22>> {}
impl<C: HasRead<ReadSlot<F, 22>>, F> ReadsFold<F> for C {}

/// What `uses(T)` grants: a settled output is read, an installed question
/// asked. Only one of the two is in scope for a type.
#[doc(hidden)]
pub struct __Used<T>(PhantomData<T>);

#[doc(hidden)]
// v2-guard: law-trait
pub trait __UsedQuestion {
    const READ: Read;
}

impl<T: WorthRecipe> __UsedQuestion for __Used<T> {
    const READ: Read = Read::Asks(crate::decl::ProducerRef::of::<T>());
}

impl<T: SettledProducer> __Used<T> {
    pub const READ: Read = Read::Uses(
        crate::decl::ProducerRef::of::<T>(),
        <<T::Subject as WorthSubject>::Input as WorthRow>::ROW_NAME,
    );
}

#[diagnostic::on_unimplemented(message = "declare shares({Q}) on {Self}")]
// v2-guard: law-trait
pub trait Shares<Q>: HasRead<ReadSlot<Q, 23>> {}
impl<C: HasRead<ReadSlot<Q, 23>>, Q> Shares<Q> for C {}
