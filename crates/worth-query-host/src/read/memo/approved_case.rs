//! Confined case evaluations cannot use a warm answer as seal evidence.
use std::sync::Arc;

use super::confined::{ConfinedCore, Footprint};
use super::engine::{self, Kind, Mode};
use super::{Confined, MemoDisclosure, Pinned, PinnedCore, PinnedSnapshot};
use crate::home::Call;
use crate::{AnswerLine, Error, StandingVerdict, Work};
use worth_id::EntityId;
use worth_query_decl::{FieldPolicy, ProducerDecl, WorthEntity};
use worth_relational::{ActionPlan, CaseReview};
use worth_value::{Timestamp, Value};

/// A reference to one published asking write. The line carries only
/// evidence. Its standing is checked anew for each attempted release.
#[derive(Clone)]
pub struct AnswerRef {
    id: [u8; 32],
    line: AnswerLine,
    deadline: Option<Timestamp>,
}

/// A case row bound to the producing call with all its ordered references.
/// Only the confined reader for this evaluation can issue the output.
pub struct CaseOutput<'read, C> {
    row: C,
    answers: Vec<AnswerRef>,
    read: std::marker::PhantomData<&'read Call<'read>>,
}

impl<'read, P, W> Confined<'read, P, W> {
    /// Seal the typed projection for this call. Attach issued answers
    /// with [`CaseOutput::answer`] before returning it to the host.
    ///
    /// ```
    /// use worth_query_decl::{worth_program, Ability, BranchAuthorization, EntityRef,
    ///     QuorumExpr, RebacPolicy, WorthAction, WorthProducer, WorthSchema};
    /// use worth_query_host::{Error, HomeBuilder};
    ///
    /// #[derive(WorthSchema)]
    /// #[worth(entity = "shop.item")]
    /// pub struct Item { price: i64, note: u64 }
    /// #[derive(WorthSchema)]
    /// #[worth(entity = "shop.quote")]
    /// pub struct Quote { price: i64 }
    /// #[derive(WorthProducer)]
    /// #[worth(producer = "shop.quote_of", required, evaluation = fresh, reads(Item::PRICE), case = Quote)]
    /// pub struct QuoteOf;
    /// const ONE: QuorumExpr = QuorumExpr::AtLeast {
    ///     count: std::num::NonZeroU8::MIN,
    ///     ability: Ability::Approve,
    ///     distinct_from_authors: true,
    /// };
    /// #[derive(WorthAction)]
    /// #[worth(action = "shop.sell", writes(Item), quorum = ONE, approves = QuoteOf)]
    /// pub struct Sell {}
    /// worth_program! {
    ///     pub struct Shop;
    ///     name: "shop", entities: [Item], actions: [Sell],
    ///     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    /// }
    /// fn install(builder: HomeBuilder<Shop>) -> HomeBuilder<Shop> {
    ///     builder.approval_case::<Sell>(|reads, id, _| {
    ///         let price = reads.field(EntityRef::new(id)?, Item::PRICE)?
    ///             .present().ok_or(Error::NotFound(id))?;
    ///         Ok(reads.case(Quote { price }))
    ///     })
    /// }
    /// ```
    pub fn case<C: WorthEntity>(&self, row: C) -> CaseOutput<'read, C> {
        CaseOutput {
            row,
            answers: Vec::new(),
            read: std::marker::PhantomData,
        }
    }
}

impl<C> CaseOutput<'_, C> {
    #[must_use]
    pub fn answer(mut self, answer: AnswerRef) -> Self {
        self.answers.push(answer);
        self
    }
}

impl<P> PinnedSnapshot<P> {
    /// Issue a reference only after locating the original asking write.
    pub fn answer_ref(&self, mut line: AnswerLine, work: &Work) -> Result<AnswerRef, Error> {
        if self.answer_standing(&mut line, work)? != StandingVerdict::Current {
            return Err(worth_relational::Error::StalePlan.into());
        }
        let (id, deadline) = line.reference()?;
        Ok(AnswerRef { id, line, deadline })
    }

    pub(crate) fn evaluate_case<W, C: WorthEntity>(
        &self,
        producer: ProducerDecl,
        action: ActionPlan,
        input: &[Option<Value>],
        check: bool,
        produce: impl for<'read> Fn(
            &Confined<'read, P, W>,
            EntityId,
        ) -> Result<CaseOutput<'read, C>, Error>,
    ) -> Result<CaseReview, Error> {
        let pinned = &self.inner.pinned;
        let disclosure = MemoDisclosure::capture(pinned)?;
        let view = &disclosure.view;
        let work = pinned.core.review_work();
        let reads = Footprint::of(producer);
        let kind = Kind {
            decl: producer,
            typed: true,
            traced: false,
        };
        let mut evaluated = None;
        let mode = Mode::Private { answering: false };
        engine::settled(pinned, &work, mode, |engine, at, left| {
            let mut evaluate = |call: &Call<'_>, on: &Arc<Pinned>| {
                let snapshot = PinnedCore { pinned: on.clone() };
                let confined = Confined::new(ConfinedCore {
                    call,
                    snapshot: &snapshot,
                    reads: &reads,
                });
                let case = produce(&confined, action.entity())?;
                evaluated = Some((case.row.into_slots()?, case.answers));
                // The slots stay typed here. Nothing keeps this answer.
                Ok(Value::Bool(true))
            };
            engine.execute(at, kind, &mut evaluate, left)?;
            Ok(((), None))
        })?;
        let (slots, references) = evaluated.ok_or(worth_relational::Error::StalePlan)?;
        let mut deadline = match C::ENTITY.deadline() {
            Some((index, _)) => match slots.get(usize::from(index)) {
                Some(Some(Value::Timestamp(end))) => Some(*end),
                Some(None) => None,
                _ => return Err(worth_relational::Error::StalePlan.into()),
            },
            None => None,
        };
        let mut ids = Vec::new();
        let mut answers = check.then(Vec::new);
        for mut reference in references {
            ids.push(reference.id);
            deadline = deadline.into_iter().chain(reference.deadline).min();
            if let Some(answers) = &mut answers {
                let standing = self.answer_standing(&mut reference.line, &work)?;
                // Undo followed by a new asking write on the old parent
                // cannot transfer a reference to that replacement.
                answers.push(
                    if standing == StandingVerdict::Current
                        && reference.line.reference()?.0 != reference.id
                    {
                        StandingVerdict::ForeignLine
                    } else {
                        standing
                    },
                );
            }
        }
        let names = C::FIELDS
            .iter()
            .map(|field| (field.shape().policy() == FieldPolicy::Open).then_some(field.name()))
            .collect();
        Ok(view.review_case(
            action,
            input,
            (producer.name(), producer.version()),
            (slots, names),
            (ids, answers, deadline),
        )?)
    }
}
