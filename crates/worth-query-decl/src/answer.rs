//! A question, its subject and the type of a supplied answer are one declaration.
use crate::{
    EntityRef, ProducerRefusal, WorthBinaryValue, WorthEntity, WorthProducer, WorthRecipe,
};
use std::marker::PhantomData;

/// Evidence is issued only by the asking transaction. It has no public
/// constructor, field codec, or writable field handle.
pub struct EvidenceRef<Q: WorthProducer>(PhantomData<Q>, std::convert::Infallible);

/// The origin of a branch row produced by an ask.
#[doc(hidden)]
pub struct AnswerOrigin<Q, S, V>(PhantomData<(Q, S, V)>);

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

    // v2-guard: law-trait
    pub trait Answer {}
    impl<A, Q, S, V> Answer for A where A: super::WorthEntity<Origin = super::AnswerOrigin<Q, S, V>> {}
}

/// An independent witnessed branch entity declared with
/// `#[worth(entity = "...", answers = Question)]`. The question is the
/// installed recipe asked about the one subject row.
///
/// ```
/// use worth_query_decl::{EntityRef, EvidenceRef, WorthAnswer, WorthProducer, WorthSchema};
/// #[derive(WorthSchema)]
/// #[worth(entity = "bank.property")]
/// pub struct Property { pub size: u64 }
/// #[derive(WorthProducer)]
/// #[worth(producer = "bank.price", evaluation = fresh, reads(Property::SIZE),
///         memo(Property::SIZE), question = EntityRef<Property>, output = u64)]
/// pub struct Price;
/// #[derive(WorthSchema)]
/// #[worth(entity = "bank.appraisal", answers = Price)]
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
    type Question: WorthRecipe<Question = EntityRef<Self::Subject>, Refusal = Self::Refusal>;
    type Refusal: ProducerRefusal;
    type Value: WorthBinaryValue + 'static;
    #[doc(hidden)]
    fn supplied(output: <Self::Question as WorthProducer>::Output) -> Option<Self::Value>;
}

impl<A, Q, S, V> WorthAnswer for A
where
    A: WorthEntity<Origin = AnswerOrigin<Q, S, V>>,
    Q: WorthRecipe<Question = EntityRef<S>>,
    Q::Output: sealed::Supply<V>,
    S: WorthEntity,
    V: WorthBinaryValue + 'static,
{
    type Subject = S;
    type Question = Q;
    type Refusal = Q::Refusal;
    type Value = V;
    fn supplied(output: Q::Output) -> Option<V> {
        sealed::Supply::supplied(output)
    }
}
