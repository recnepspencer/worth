//! The doors that ask an installed question. A caller names a recipe and
//! its operands and never supplies code, so equal questions have equal
//! answers whoever asks first.
use std::any::TypeId;
use std::sync::Arc;

use worth_exec::Work;
use worth_id::EntityId;
use worth_query_decl::{
    lowering::Uses, Answer, Declares, NoRefusal, Producer, WorthBinaryValue, WorthProducer,
    WorthQuestion, WorthRecipe,
};
use worth_relational::RecipeStamp;
use worth_value::{decode_admitted, encode_column, DecodeBudget, RawBytes, Value};

use super::confined::{ConfinedCore, Footprint};
use super::engine::{self, Mode};
use super::Confined;
use crate::error::Demanded;
use crate::home::{Asks, Call, Pinned, Question, Recipe};
use crate::memo::stored::stamp;
use crate::read::{JobContext, PinnedCore};
use crate::Error;

type Reply<W> = Answer<<W as WorthProducer>::Output, <W as WorthProducer>::Refusal>;

/// The tag of an answer, so that a refusal never digests as an output.
const ANSWERED: u8 = 0;
const DECLINED: u8 = 1;

pub(super) fn encoded<W: WorthRecipe>(question: &W::Question) -> Result<Question, Error> {
    let bytes = encode_column(question)?.into_vec();
    if bytes.len() > RecipeStamp::MAX_QUESTION_BYTES {
        return Err(Error::QuestionTooLarge);
    }
    Ok((stamp(W::PRODUCER), RawBytes::try_new(bytes)?))
}

fn corrupt() -> Error {
    worth_relational::Error::Corrupt("recipe answer").into()
}

fn question<W: WorthRecipe>(bytes: &[u8]) -> Result<W::Question, Error> {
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

pub(super) fn decoded<W: WorthRecipe>(value: &Value) -> Result<Reply<W>, Error> {
    let Value::Bytes(bytes) = value else {
        return Err(corrupt());
    };
    match bytes.as_bytes() {
        [ANSWERED, output @ ..] => Ok(Answer::Answered(decode_admitted(
            output,
            DecodeBudget::STORED,
        )?)),
        [DECLINED, refusal @ ..] => Ok(Answer::Declined(decode_admitted(
            refusal,
            DecodeBudget::STORED,
        )?)),
        _ => Err(corrupt()),
    }
}

/// `answer` as the one implementation of question `W`.
pub(crate) fn installed<P: 'static, W: WorthRecipe>(
    answer: impl Fn(&Confined<'_, P, W>, &W::Question) -> Result<W::Output, Demanded<W::Refusal>>
        + Send
        + Sync
        + 'static,
) -> Recipe {
    let decl = W::PRODUCER;
    let reads = Footprint::of(decl);
    let run = move |call: &Call<'_>, on: &Arc<Pinned>, bytes: &[u8]| {
        let asked = question::<W>(bytes)?;
        let snapshot = PinnedCore { pinned: on.clone() };
        let confined = Confined::new(ConfinedCore {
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

fn about<W: WorthRecipe>(bytes: &[u8]) -> Result<Option<EntityId>, Error> {
    Ok(question::<W>(bytes)?.about())
}

/// Settles `question` for whoever holds `head`, under `work`.
pub(super) fn ask<W: WorthRecipe>(
    (head, work): (&PinnedCore, &Work),
    question: &W::Question,
    mode: Mode,
) -> Result<Reply<W>, Error> {
    let question = encoded::<W>(question)?;
    let settled = engine::answer(&head.pinned, work, &question, mode)?;
    decoded::<W>(&settled.cached.value)
}

impl<P> crate::PinnedSnapshot<P> {
    /// Ask in a job bounded by the home's managed-job ceiling. For a tighter
    /// budget or caller cancellation, use [`Self::compute_job`].
    pub fn ask<W: WorthRecipe>(&self, question: &W::Question) -> Result<Reply<W>, Error>
    where
        P: Declares<Producer, W>,
    {
        let budget = self.inner.pinned.core.config.execution.managed_jobs;
        let job = self.compute_job(budget, crate::CancellationSource::new().token())?;
        Ok(job.run(|job| job.ask::<W>(question))?.0)
    }
}

impl<P, S> JobContext<'_, P, S> {
    /// Asks an installed question on the job's snapshot, under its work. An
    /// answer is reused while everything it read, and every answer it was
    /// given, still stands. A refusal the recipe declares is an answer too.
    /// Requests asking the same share one run. On a preview the answer rests
    /// on the unpublished rows, and nothing is published by asking.
    pub fn ask<W: WorthRecipe>(&self, question: &W::Question) -> Result<Reply<W>, Error>
    where
        P: Declares<Producer, W>,
    {
        ask::<W>((self.head, self.work()), question, Mode::Ask)
    }
}

impl<P, W: WorthProducer> Confined<'_, P, W> {
    /// Asks a question this recipe declares it uses, on the same pin and
    /// under the same work. The answer holds until the child's answer
    /// changes, however much the child read. A refusal the child declares is
    /// an answer. A stop of the request ends every recipe around it, and
    /// nothing answered around another failure is kept.
    pub fn ask<C: WorthRecipe>(
        &self,
        question: &C::Question,
    ) -> Result<Reply<C>, Demanded<W::Refusal>>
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
    ) -> Result<Vec<Reply<C>>, Demanded<W::Refusal>>
    where
        C: WorthRecipe<Output: Send, Question: Sync>,
        W: Uses<C>,
    {
        self.asked::<C>(questions)
    }

    fn asked<C: WorthRecipe>(
        &self,
        questions: &[C::Question],
    ) -> Result<Vec<Reply<C>>, Demanded<W::Refusal>> {
        let call = self.inner.call;
        let encoded = call.read(|| questions.iter().map(encoded::<C>).collect())?;
        let answers = call
            .ask(Asks::Questions(encoded))
            .map_err(Demanded::widen)?;
        let decode = || answers.iter().map(|value| decoded::<C>(value)).collect();
        Ok(call.read(decode)?)
    }
}
