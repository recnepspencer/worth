//! Installed questions. A parent suspends at an ask, without leaving
//! a native call frame or a flight another computation could wait on.
mod settle;

use super::{Error, PinnedSnapshot};
use crate::disclose::{disclose_rows, projected, DisclosedEntity};
use crate::memo::stored::stamp;
use crate::schema::recipe::decode;
use crate::{Home, PreviewSnapshot, RecipeContext};
use std::task::Poll;
use worth_exec::{ChargedBytes, Work};
use worth_query_decl::{
    Answer, Declares, Entity, EntityRef, Producer, WorthEntity, WorthProducer, WorthProjection,
    WorthRecipe,
};
use worth_relational::{FieldSelection, RecipeStamp, RecordedRead};
use worth_value::{encode_column, InlineBytes};

type Reply<W> = Answer<<W as WorthProducer>::Output, <W as WorthRecipe>::Rejection>;
type Question = (RecipeStamp, InlineBytes);

fn encode<W: WorthRecipe>(question: W::Question) -> Result<Question, Error> {
    let bytes = encode_column(&question)?.into_vec();
    if bytes.len() > RecipeStamp::MAX_QUESTION_BYTES {
        return Err(Error::QuestionTooLarge);
    }
    Ok((stamp(W::PRODUCER), InlineBytes::try_new(bytes)?))
}

impl<P> PinnedSnapshot<P> {
    /// Settle an installed question under this pin's authority.
    pub fn ask<W: WorthRecipe>(&self, question: W::Question) -> Result<Reply<W>, Error>
    where
        P: Declares<Producer, W>,
    {
        settle::ask::<W>(&self.inner, question, false, None)
    }
}

impl<P> PreviewSnapshot<'_, P> {
    /// Evaluate on the unpublished candidate, with no memo publication.
    pub fn ask<W: WorthRecipe>(&self, question: W::Question) -> Result<Reply<W>, Error>
    where
        P: Declares<Producer, W>,
    {
        settle::ask::<W>(self.settled, question, false, None)
    }
}

impl<P> PinnedSnapshot<P> {
    pub(crate) fn ask_under<W: WorthRecipe>(
        &self,
        question: W::Question,
        work: &Work,
    ) -> Result<Reply<W>, Error>
    where
        P: Declares<Producer, W>,
    {
        settle::ask::<W>(&self.inner, question, false, Some(work))
    }
}

impl<P> Home<P> {
    /// Publish the question and its demanded children as one durable batch.
    pub fn ask_persisted<W: WorthRecipe>(
        &self,
        pin: &PinnedSnapshot<P>,
        question: W::Question,
    ) -> Result<Reply<W>, Error>
    where
        P: Declares<Producer, W>,
    {
        super::persisted::admit(&self.core, pin.pinned()?, W::PRODUCER)?;
        settle::ask::<W>(&pin.inner, question, true, None)
    }
}

impl<P> RecipeContext<'_, P> {
    fn checked<T>(&self, result: Result<T, Error>) -> Result<T, Error> {
        result.inspect_err(|error| {
            self.inner
                .exchange
                .borrow_mut()
                .failed
                .get_or_insert_with(|| error.clone());
        })
    }

    /// Yield one typed child to the stack. The host resumes this call only
    /// with the child's released answer. A Stop never resumes the parent.
    pub async fn ask<W: WorthRecipe>(&mut self, question: W::Question) -> Result<Reply<W>, Error>
    where
        P: Declares<Producer, W>,
    {
        let child = self.checked(encode::<W>(question))?;
        {
            let mut exchange = self.inner.exchange.borrow_mut();
            if exchange.request.is_some() || exchange.answer.is_some() {
                // An abandoned ask must never supply a different ask's reply.
                exchange.failed = Some(Error::CyclicProducerDependency);
                return Err(Error::CyclicProducerDependency);
            }
            exchange.request = Some(child);
        }
        let answer = std::future::poll_fn(|_| {
            self.inner
                .exchange
                .borrow_mut()
                .answer
                .take()
                .map_or(Poll::Pending, Poll::Ready)
        })
        .await;
        self.checked(decode::<W>(&answer))
    }

    /// Charge extra recipe work to the enclosing managed job, when present.
    pub fn charge(&self, units: u64, bytes: u64) -> Result<(), Error> {
        self.checked(charge(self.inner.work, units, bytes))
    }

    fn track<E: WorthEntity>(
        &self,
        id: EntityRef<E>,
        fields: Option<&[usize]>,
    ) -> Result<(), Error> {
        let decl = self.inner.decl;
        if !decl.read_set().contains(&E::ROW_NAME)
            || decl.memo_footprint().is_some_and(|scope| {
                fields.is_none_or(|fields| {
                    fields.iter().any(|i| {
                        !scope
                            .fields()
                            .iter()
                            .any(|field| field.row() == E::ROW_NAME && field.index() == *i)
                    })
                })
            })
        {
            return Err(Error::OutsideFootprint {
                reading: decl.name(),
                row: E::ROW_NAME,
            });
        }
        let layout = self.inner.schema.layout(id.id().table())?;
        let aspects = match fields {
            Some(indices) => FieldSelection::Fields(
                indices
                    .iter()
                    .map(|&i| layout.aspect_of(i))
                    .collect::<Result<_, _>>()?,
            ),
            None => FieldSelection::Whole,
        };
        (self.inner.observe)(RecordedRead::Row {
            row: id.id(),
            aspects,
        });
        Ok(())
    }

    /// Read a disclosed row, recording absence too.
    pub fn row_dynamic<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<Option<E::View>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.checked(self.track(id, None).and_then(|()| {
            let layout = self.inner.schema.layout(id.id().table())?;
            disclose_rows(&self.inner.view, layout, &[id.id()])?
                .pop()
                .map(|(row, slots)| DisclosedEntity::<E>::new(row.entity(), slots).view())
                .transpose()
        }))
    }

    /// Read the declared projection on this pin.
    pub fn project<M: WorthProjection>(&self, id: EntityRef<M::Of>) -> Result<M, Error>
    where
        P: Declares<Entity, M::Of>,
    {
        self.checked(self.track(id, Some(M::FIELDS)).and_then(|()| {
            let layout = self.inner.schema.layout(id.id().table())?;
            projected::<M>(&self.inner.view, layout, &[id.id()])?
                .pop()
                .map(|(_, m)| m)
                .ok_or(Error::NotFound(id.id()))
        }))
    }
}

fn charge(work: Option<&Work>, units: u64, bytes: u64) -> Result<(), Error> {
    if let Some(work) = work {
        if let Some(error) = work.exceeded() {
            return Err(error.into());
        }
        work.charge(units, ChargedBytes::new(bytes))?;
    }
    Ok(())
}

impl<P> RecipeContext<'_, P> {
    /// Read the settled pairs at a right endpoint, retaining the exact
    /// page routes and all witnesses required to release the page.
    pub fn pairs_of_right<W: worth_query_decl::WorthPairProducer>(
        &self,
        end: worth_query_decl::EndRef<W::Right>,
    ) -> Result<crate::SettledPage<W::Row>, Error>
    where
        P: Declares<worth_query_decl::PairProducer, W>,
    {
        use crate::read::pairs::{PairsOf, Side};
        use worth_query_decl::{FieldType, WorthRow};
        self.checked((|| {
            let decl = self.inner.decl;
            if decl.memo_footprint().is_some() || !decl.read_set().contains(&W::Row::ROW_NAME) {
                return Err(Error::OutsideFootprint {
                    reading: decl.name(),
                    row: W::Row::ROW_NAME,
                });
            }
            let schema = self.inner.schema;
            let asked = PairsOf::new::<W>(Side::Right, end.to_value()?, None)?;
            let by = schema.settled_by(W::NAME)?;
            let mut routes = super::dependencies::page_routes(schema, by)?;
            let (rows, gaps) = asked.answer(&self.inner.view, schema, by, &mut routes)?;
            let page = crate::SettledPage::disclosed(&self.inner.view, by, rows, gaps)?;
            (self.inner.observe)(RecordedRead::Pairs {
                producer: W::NAME,
                operands: encode_column(&asked)?.into_vec(),
                routes,
            });
            Ok(page)
        })())
    }
}
