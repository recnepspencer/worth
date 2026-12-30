//! The installed code for a named question. A continuation is polled only
//! by the settling pin. It can suspend on one ordered child at a time.
use super::Lowered;
use crate::Error;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    marker::PhantomData,
    rc::Rc,
    sync::Arc,
    task::{Context, Poll, Waker},
};
use worth_query_decl::{Answer, ProducerDecl, WorthBinaryValue, WorthRecipe};
use worth_relational::{ReadView, RecipeStamp, RecordedRead};
use worth_value::{decode_admitted, encode_column, DecodeBudget, InlineBytes, Value};

pub(crate) type Resume<'a> = Box<dyn FnMut() -> Poll<Result<Value, Error>> + 'a>;
type Start = dyn Fn(Invocation<'_>, InlineBytes) -> Result<Resume<'_>, Error> + Send + Sync;
pub(crate) type Recipes = BTreeMap<&'static str, Arc<Start>>;

#[derive(Default)]
pub(crate) struct Exchange {
    pub(crate) request: Option<(RecipeStamp, InlineBytes)>,
    pub(crate) answer: Option<Arc<Value>>,
    pub(crate) failed: Option<Error>,
}

pub(crate) struct Invocation<'a> {
    pub(crate) schema: &'a Lowered,
    pub(crate) view: Arc<ReadView>,
    pub(crate) decl: ProducerDecl,
    pub(crate) exchange: Rc<RefCell<Exchange>>,
    pub(crate) observe: Box<dyn Fn(RecordedRead) + 'a>,
    pub(crate) work: Option<&'a worth_exec::Work>,
}

/// The reads and ordered child questions available to an installed recipe.
/// Only child questions may suspend execution. Other pending futures refuse.
pub struct RecipeContext<'a, P> {
    pub(crate) inner: Invocation<'a>,
    program: PhantomData<fn(P) -> P>,
}

pub(crate) fn install<P: 'static, W: WorthRecipe>(
    run: impl for<'a> AsyncFn(
            RecipeContext<'a, P>,
            W::Question,
        ) -> Result<Answer<W::Output, W::Rejection>, Error>
        + Send
        + Sync
        + 'static,
) -> Arc<Start> {
    let run = Arc::new(run);
    Arc::new(move |inner, bytes| {
        let question = decode_admitted(bytes.as_bytes(), DecodeBudget::STORED)?;
        let context = RecipeContext {
            inner,
            program: PhantomData,
        };
        let run = run.clone();
        let mut future = Box::pin(async move {
            match run(context, question).await? {
                Answer::Answered(t) => tagged(0, &t),
                Answer::Declined(r) => tagged(1, &r),
            }
        });
        Ok(Box::new(move || {
            future
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
        }))
    })
}

fn tagged(tag: u8, payload: &impl WorthBinaryValue) -> Result<Value, Error> {
    let mut bytes = vec![tag];
    bytes.extend(encode_column(payload)?.into_vec());
    Ok(Value::Bytes(InlineBytes::try_new(bytes)?))
}

pub(crate) fn decode<W: WorthRecipe>(
    value: &Value,
) -> Result<Answer<W::Output, W::Rejection>, Error> {
    if let Value::Bytes(bytes) = value {
        match bytes.as_bytes() {
            [0, t @ ..] => return Ok(Answer::Answered(decode_admitted(t, DecodeBudget::STORED)?)),
            [1, r @ ..] => return Ok(Answer::Declined(decode_admitted(r, DecodeBudget::STORED)?)),
            _ => {}
        }
    }
    Err(worth_relational::Error::Corrupt("recipe answer").into())
}
