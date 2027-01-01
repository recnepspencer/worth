//! A question, its subject and the type of a supplied answer are one declaration.
use crate::decl::QuestionSpec;
use crate::decl::WorthEntity;
use crate::decl::WorthProducer;

use crate::field::{__DerivedFieldMarker, FieldShape, FieldType};
use crate::refusal::ProducerRefusal;
use crate::Error;
use crate::{EntityRef, WorthBinaryValue};
use std::marker::PhantomData;
use worth_value::{TypeFingerprint, Value};

/// Evidence is issued only by the asking transaction. It has no public
/// constructor, field codec, or writable field handle.
pub struct EvidenceRef<Q: WorthProducer>(PhantomData<Q>, std::convert::Infallible);

/// The origin of a branch row produced by an ask. `M` says who supplies
/// its value.
#[doc(hidden)]
pub struct AnswerOrigin<Q, S, V, M>(PhantomData<(Q, S, V, M)>);

/// The question's own output is the value: `#[worth(answer)]`.
pub struct Computed(std::convert::Infallible);

/// A person supplies the value through the host's `Draft::answer`:
/// `#[worth(answer = person)]`.
pub struct Person(std::convert::Infallible);

/// Marks an answer supplied by a job. Authority comes from the open home.
pub enum JobAnswered {}

/// An external job supplies the value for `#[worth(answer = job)]`.
pub struct ByJob<K>(PhantomData<K>, std::convert::Infallible);

/// What the question of answer `A` tells whoever answers it.
pub type QuestionOf<A> = <<A as WorthAnswer>::Question as WorthProducer>::Output;
/// The typed reason a value of answer `A` is refused.
pub type RefusalOf<A> = <A as WorthAnswer>::Refusal;

mod sealed {
    // Only the producer's declared output may supply the value. A producer
    // returning Option<V> can also leave the question open.
    // v2-guard: law-trait
    pub trait Supply<V> {
        fn supplied(self) -> Option<V>;
    }
    impl<V> Supply<V> for V {
        fn supplied(self) -> Option<V> {
            Some(self)
        }
    }
    impl<V> Supply<V> for Option<V> {
        fn supplied(self) -> Option<V> {
            self
        }
    }

    // Who may supply `V` for a question answered with `O`.
    // v2-guard: law-trait
    pub trait Source<O, V> {
        type Permit;
        fn supplied(output: O) -> Option<V>;
    }
    impl<O: Supply<V>, V> Source<O, V> for super::Computed {
        type Permit = super::Computed;
        fn supplied(output: O) -> Option<V> {
            output.supplied()
        }
    }
    impl<O, V> Source<O, V> for super::Person {
        type Permit = super::Person;
        fn supplied(_: O) -> Option<V> {
            None
        }
    }
    impl<O, V, K> Source<O, V> for super::ByJob<K> {
        type Permit = K;
        fn supplied(_: O) -> Option<V> {
            None
        }
    }

    // v2-guard: law-trait
    pub trait Answer {}
    impl<A, Q, S, V, M> Answer for A where
        A: super::WorthEntity<Origin = super::AnswerOrigin<Q, S, V, M>>
    {
    }
}

/// An independent witnessed branch entity declared with
/// `#[worth(name = "...", answers = Question)]`. The question is the
/// installed recipe asked about the one subject row.
///
/// ```
/// use worth_query_decl::lowering::WorthAnswer;
/// use worth_query_decl::{EntityRef, EvidenceRef, WorthEntity};
/// #[derive(WorthEntity)]
/// #[worth(name = "bank.property")]
/// pub struct Property { pub size: u64 }
/// #[worth_query_decl::question(name = "bank.price", question = EntityRef<Property>, output = u64)]
/// pub struct Price;
/// #[derive(WorthEntity)]
/// #[worth(name = "bank.appraisal", answers = Price)]
/// pub struct Appraisal {
///     pub property: EntityRef<Property>,
///     #[worth(evidence)] pub asked: EvidenceRef<Price>,
///     #[worth(answer)] pub value: Option<u64>,
/// }
/// fn price<A: WorthAnswer<Question = Price, Subject = Property, Value = u64>>() {}
/// price::<Appraisal>();
/// ```
// v2-guard: law-trait
pub trait WorthAnswer: WorthEntity + sealed::Answer {
    type Subject: WorthEntity;
    type Question: QuestionSpec<Question = EntityRef<Self::Subject>, Refusal = Self::Refusal>;
    type Refusal: ProducerRefusal;
    type Value: WorthBinaryValue + 'static;
    /// Who may supply the value once the question is asked: [`Person`],
    /// a job's private permit, or nobody when the question computes it.
    type Supplier;
    #[doc(hidden)]
    fn supplied(output: <Self::Question as WorthProducer>::Output) -> Option<Self::Value>;
}

impl<A, Q, S, V, M> WorthAnswer for A
where
    A: WorthEntity<Origin = AnswerOrigin<Q, S, V, M>>,
    Q: QuestionSpec<Question = EntityRef<S>>,
    M: sealed::Source<Q::Output, V>,
    S: WorthEntity,
    V: WorthBinaryValue + 'static,
{
    type Subject = S;
    type Question = Q;
    type Refusal = Q::Refusal;
    type Value = V;
    type Supplier = M::Permit;
    fn supplied(output: Q::Output) -> Option<V> {
        M::supplied(output)
    }
}

/// A typed citation in an approval case. Its codec carries only the row
/// identity. Every evaluation resolves it under the reader's disclosure,
/// including citations decoded from storage. Keep citations in named
/// fields, each required or optional. There is deliberately no binary
/// codec that could hide one inside an opaque collection or composite.
pub struct AnswerRef<A: WorthAnswer>(EntityRef<A>);

impl<A: WorthAnswer> WorthBinaryValue for AnswerRef<A> {
    const FINGERPRINT: TypeFingerprint = <Self as FieldType>::IDENTITY;
    const MIN_WIRE_BYTES: usize = EntityRef::<A>::MIN_WIRE_BYTES;
    fn encode(&self, out: &mut worth_value::ColumnWriter) -> Result<(), worth_value::Error> {
        self.0.encode(out)
    }
    fn decode(input: &mut worth_value::ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        EntityRef::decode(input).map(Self)
    }
}
impl<A: WorthAnswer> Copy for AnswerRef<A> {}
impl<A: WorthAnswer> Clone for AnswerRef<A> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<A: WorthAnswer> __DerivedFieldMarker for AnswerRef<A> {
    type Storage = crate::field::__DerivedSlot;
    const CONTENT: crate::field::__DerivedLayout = EntityRef::<A>::CONTENT;
}

impl<A: WorthAnswer> FieldType for AnswerRef<A> {
    const ANSWER_REF: bool = true;
    const REFERENCE_TARGET: Option<std::any::TypeId> = EntityRef::<A>::REFERENCE_TARGET;
    const SHAPE: FieldShape = EntityRef::<A>::SHAPE;
    const IDENTITY: TypeFingerprint = TypeFingerprint::__derived_new("worth.answer_ref", 1)
        .__derived_field("answer", EntityRef::<A>::FINGERPRINT);

    fn to_value(self) -> Result<Value, Error> {
        self.0.to_value()
    }
    fn from_value(value: &Value) -> Result<Self, Error> {
        Ok(Self(EntityRef::from_value(value)?))
    }
}
