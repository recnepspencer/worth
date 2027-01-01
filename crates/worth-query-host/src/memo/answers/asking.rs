//! The doors that ask an installed question. A caller names a recipe and
//! its operands and never supplies code, so equal questions have equal
//! answers whoever asks first.
use std::any::TypeId;
use std::sync::Arc;

use worth_exec::Work;
use worth_id::EntityId;
use worth_query_decl::lowering::{
    Declares, NoRefusal, Producer, QuestionSpec, WorthProducer, WorthQuestion,
};
use worth_query_decl::{lowering::Uses, Reply, WorthBinaryValue};
use worth_relational::RecipeStamp;
use worth_value::{decode_admitted, encode_column, DecodeBudget, RawBytes, Value};

use super::engine::{self, Mode};
use super::recording::{Footprint, Recording};
use super::{ReadHead, Reads};
use crate::home::{Asks, Call, Pinned, Question, Recipe};
use crate::read::{JobContext, PinnedCore};
use crate::Error;
use worth_query_runtime::stored_stamp as stamp;
use worth_query_runtime::Demanded;

type ProducerReply<W> = Reply<<W as WorthProducer>::Output, <W as WorthProducer>::Refusal>;

/// The tag of an answer, so that a refusal never digests as an output.
const ANSWERED: u8 = 0;
const DECLINED: u8 = 1;

pub(super) fn encoded<W: QuestionSpec>(question: &W::Question) -> Result<Question, Error> {
    let bytes = encode_column(question)?.into_vec();
    if bytes.len() > RecipeStamp::MAX_QUESTION_BYTES {
        return Err(worth_query_runtime::error_from_inner(
            worth_query_runtime::ErrorInner::QuestionTooLarge,
        ));
    }
    Ok((stamp(W::PRODUCER), RawBytes::try_new(bytes)?))
}

fn corrupt() -> Error {
    worth_relational::Error::Corrupt("recipe answer").into()
}

fn question<W: QuestionSpec>(bytes: &[u8]) -> Result<W::Question, Error> {
    Ok(decode_admitted(bytes, DecodeBudget::STORED)?)
}

fn tagged(tag: u8, payload: &impl WorthBinaryValue) -> Result<Value, Error> {
    let mut bytes = vec![tag];
    bytes.extend(encode_column(payload)?.into_vec());
    Ok(Value::Bytes(RawBytes::try_new(bytes)?))
}

pub(super) fn declined(value: &Value) -> bool {
    matches!(value, Value::Bytes(bytes) if matches!(bytes.as_bytes(), [DECLINED, ..]))
}

pub(super) fn decoded<W: QuestionSpec>(value: &Value) -> Result<ProducerReply<W>, Error> {
    let Value::Bytes(bytes) = value else {
        return Err(corrupt());
    };
    match bytes.as_bytes() {
        [ANSWERED, output @ ..] => Ok(Reply::Answered(decode_admitted(
            output,
            DecodeBudget::STORED,
        )?)),
        [DECLINED, refusal @ ..] => Ok(Reply::Declined(decode_admitted(
            refusal,
            DecodeBudget::STORED,
        )?)),
        _ => Err(corrupt()),
    }
}

/// `answer` as the one implementation of question `W`.
pub(crate) fn installed<P: 'static, W: QuestionSpec>(
    answer: impl Fn(&Reads<'_, P, W>, &W::Question) -> Result<W::Output, Demanded<W::Refusal>>
        + Send
        + Sync
        + 'static,
) -> Recipe {
    let decl = W::PRODUCER;
    let reads = Footprint::of(decl);
    let run = move |call: &Call<'_>, on: &Arc<Pinned>, bytes: &[u8]| {
        let asked = question::<W>(bytes)?;
        let snapshot = PinnedCore { pinned: on.clone() };
        let confined = Reads::new(Recording {
            call,
            snapshot: &snapshot,
            reads: &reads,
        });
        match answer(&confined, &asked) {
            Ok(output) => Ok(tagged(ANSWERED, &output)?),
            Err(Demanded::Refused(refusal)) => Ok(tagged(DECLINED, &refusal)?),
            Err(Demanded::Stopped(stop)) => Err(Demanded::Stopped(stop)),
            Err(Demanded::Host(error)) => Err(Demanded::Host(error)),
        }
    };
    Recipe {
        decl,
        typed: TypeId::of::<W::Refusal>() != TypeId::of::<NoRefusal>(),
        about: about::<W>,
        run: Arc::new(run),
        traced: false,
    }
}

fn about<W: QuestionSpec>(bytes: &[u8]) -> Result<Option<EntityId>, Error> {
    Ok(question::<W>(bytes)?.about())
}

/// Settles `question` for whoever holds `head`, under `work`.
pub(super) fn ask<W: QuestionSpec>(
    (head, work): (&PinnedCore, &Work),
    question: &W::Question,
    mode: Mode,
) -> Result<ProducerReply<W>, Error> {
    let question = encoded::<W>(question)?;
    let settled = engine::answer(&head.pinned, work, &question, mode)?;
    decoded::<W>(&settled.cached.value)
}

impl<P> ReadHead<P> {
    /// The answer `ask` would give here without running any recipe, or `None`.
    /// A declared refusal is an answer. Never waits for a run under way.
    /// `None` says only that asking would compute, nothing about the data.
    ///
    /// Recipes cannot branch on cache state.
    /// ```compile_fail,E0599
    /// use worth_query_decl::lowering::{Declares, Producer, QuestionSpec, Uses, WorthProducer};
    /// use worth_query_host::Reads;
    /// fn probe<P, W, C>(reads: &Reads<'_, P, W>, question: &C::Question)
    /// where P: Declares<Producer, C>, W: WorthProducer + Uses<C>, C: QuestionSpec {
    ///     let _ = reads.ask::<C>(question);
    ///     let _ = reads.cached_answer::<C>(question);
    /// }
    /// ```
    pub fn cached_answer<W: QuestionSpec>(
        &self,
        question: &W::Question,
    ) -> Result<Option<Reply<W::Output, W::Refusal>>, Error>
    where
        P: Declares<Producer, W>,
    {
        super::persisted::reusable(W::PRODUCER)?;
        let pinned = self.inner.pinned_arc()?;
        let question = encoded::<W>(question)?;
        let work = pinned.core.admission_work();
        engine::recall(pinned, &work, &question)?
            .map(|settled| decoded::<W>(&settled.cached.value))
            .transpose()
    }
}

impl<P, S> JobContext<'_, P, S> {
    /// Asks an installed question on the job's snapshot, under its work. An
    /// answer is reused while everything it read, and every answer it was
    /// given, still stands. A refusal the recipe declares is an answer too.
    /// Requests asking the same share one run. On a preview the answer rests
    /// on the unpublished rows, and nothing is published by asking.
    pub fn ask<W: QuestionSpec>(&self, question: &W::Question) -> Result<ProducerReply<W>, Error>
    where
        P: Declares<Producer, W>,
    {
        ask::<W>((self.head, self.work()), question, Mode::Ask)
    }

    /// Evaluate in order on this job's snapshot and shared budget.
    pub fn ask_each<W: QuestionSpec>(
        &self,
        questions: &[W::Question],
    ) -> Result<Vec<ProducerReply<W>>, Error>
    where
        P: Declares<Producer, W>,
    {
        if questions.is_empty() {
            return Ok(Vec::new());
        }
        let encoded = questions
            .iter()
            .map(encoded::<W>)
            .collect::<Result<Vec<_>, _>>()?;
        let results = engine::settled(
            &self.head.pinned,
            self.work(),
            Mode::Ask,
            |engine, at, left| Ok((engine.each(at, &encoded, left)?, None)),
        )?;
        results
            .iter()
            .map(|reply| decoded::<W>(&reply.cached.value))
            .collect()
    }
}

impl<P, W: WorthProducer> Reads<'_, P, W> {
    /// Asks a question this recipe declares it uses, on the same pin and
    /// under the same work. The answer holds until the child's answer
    /// changes, however much the child read. A refusal the child declares is
    /// an answer. A stop of the request ends every recipe around it, and
    /// nothing answered around another failure is kept.
    pub fn ask<C: QuestionSpec>(
        &self,
        question: &C::Question,
    ) -> Result<ProducerReply<C>, Demanded<W::Refusal>>
    where
        W: Uses<C>,
    {
        let answers = self.asked::<C>(std::slice::from_ref(question))?;
        let answer = answers.into_iter().next();
        Ok(answer.ok_or_else(corrupt)?)
    }

    /// Asks independent questions of one recipe on the workers to spare. The
    /// answers, their order and what this recipe rests on are those of
    /// asking one after the other.
    pub fn ask_each<C>(
        &self,
        questions: &[C::Question],
    ) -> Result<Vec<ProducerReply<C>>, Demanded<W::Refusal>>
    where
        C: QuestionSpec<Output: Send, Question: Sync>,
        W: Uses<C>,
    {
        self.asked::<C>(questions)
    }

    fn asked<C: QuestionSpec>(
        &self,
        questions: &[C::Question],
    ) -> Result<Vec<ProducerReply<C>>, Demanded<W::Refusal>> {
        let call = self.inner.call;
        let encoded = call.read(|| questions.iter().map(encoded::<C>).collect())?;
        let answers = call
            .ask(Asks::Questions(encoded))
            .map_err(Demanded::widen)?;
        let decode = || answers.iter().map(|value| decoded::<C>(value)).collect();
        Ok(call.read(decode)?)
    }
}
