//! Confined case evaluations cannot use a warm answer as seal evidence.
use super::{Call, Confined, Demanded, Error, Inherited, MemoDisclosure, PinnedSnapshot, Reading};
use crate::{AnswerLine, StandingVerdict, Work};
use worth_id::EntityId;
use worth_query_decl::{FieldPolicy, NoRefusal, ProducerDecl, WorthEntity};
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

impl<'read, P> Confined<'read, P> {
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

    pub(crate) fn evaluate_case<C: WorthEntity>(
        &self,
        producer: ProducerDecl,
        action: ActionPlan,
        input: &[Option<Value>],
        check: bool,
        produce: impl for<'read> Fn(
            &Confined<'read, P>,
            EntityId,
        ) -> Result<CaseOutput<'read, C>, Error>,
    ) -> Result<CaseReview, Error> {
        let pinned = self.pinned()?;
        let disclosure = MemoDisclosure::capture(pinned)?;
        let view = &disclosure.view;
        let work = pinned.core.review_work();
        let mut call = Call::new(&work, Inherited::default(), true);
        let mut references = Vec::new();
        let key = action.input_digest();
        let reading = Reading::for_rows(&key, &[])
            .with_dynamic_reads()
            .with_queries();
        call.enter(pinned, producer, &reading)?;
        let (_, slots) = self.inner.compute(
            producer,
            &disclosure,
            reading,
            &mut |inner| {
                let result = produce(&Confined::new(inner), action.entity())?;
                references = result.answers;
                Ok::<_, Demanded<NoRefusal>>(result.row.into_slots().map_err(Error::from)?)
            },
            &mut call,
        )?;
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
