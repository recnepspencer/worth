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

macro_rules! read_capabilities {
    ($($bound:ident $(<$ty:ident $(, const $field:ident: u16 $(= $default:literal)?)?>)? => $kind:literal, $message:literal;)*) => {
        $(
            #[diagnostic::on_unimplemented(message = $message)]
            // v2-guard: law-trait
            pub trait $bound $(<$ty $(, const $field: u16 $(= $default)?)?>)?:
                HasRead<ReadSlot<read_capabilities!(@type $($ty)?), $kind $($(, $field)?)?>> {}
            impl<C $(, $ty $(, const $field: u16)?)?> $bound $(<$ty $(, $field)?>)? for C
            where C: HasRead<ReadSlot<read_capabilities!(@type $($ty)?), $kind $($(, $field)?)?>> {}
        )*
    };
    (@type) => { () };
    (@type $ty:ident) => { $ty };
}

read_capabilities! {
    ReadsField<E, const F: u16> => 0, "declare reads({E}::FIELD) on {Self} for position {F}";
    EvaluatesField<E, const F: u16> => 1, "declare evaluates({E}::FIELD) on {Self} for position {F}";
    ReadsOutgoing<R> => 2, "declare outgoing({R}) on {Self}";
    ReadsIncoming<R> => 3, "declare incoming({R}) on {Self}";
    Uses<P> => 4, "declare uses({P}) on {Self}";
    Probes<I> => 5, "declare probes({I}) on {Self}";
    ReadsNames<S> => 6, "declare names({S}) on {Self}";
    ReadsLinked<L, const F: u16 = 0> => 7, "declare linked({L}) on {Self}";
    ReadsEarlierField<E, const F: u16> => 8, "declare reads_earlier({E}::FIELD) on {Self} for position {F}";
    UsesEarlier<P> => 9, "declare uses_earlier({P}) on {Self}";
    ProbesEarlier<I> => 10, "declare probes_earlier({I}) on {Self}";
    ReadsDeparting<E, const F: u16> => 11, "declare departing({E}::FIELD) on {Self} for position {F}";
    ReadsPredecessor<R> => 12, "declare predecessor({R}) on {Self}";
    Disputes<S> => 13, "declare disputes({S}) on {Self}";
    Reaches<R> => 14, "declare reaches({R}) on {Self}";
    Includes<S> => 15, "declare includes({S}) on {Self}";
    Ranked => 16, "declare rank and owner on {Self}";
    Targets<E> => 17, "declare targets({E}) on {Self}";
    Departures<E> => 18, "declare departing({E}) on {Self}";
    ReadsPresence<E> => 19, "{Self} cannot check presence. Only ordinary reads({E}::FIELD) grant exists";
    EarlierPresence<E> => 20, "declare reads_earlier({E}::FIELD) on {Self} for presence";
    ReadsReduction<R> => 21, "declare reductions({R}) on {Self}";
    ReadsFold<F> => 22, "declare folds({F}) on {Self}";
    Shares<Q> => 23, "declare shares({Q}) on {Self}";
}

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
