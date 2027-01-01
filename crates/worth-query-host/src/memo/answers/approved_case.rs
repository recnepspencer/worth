//! Reads case evaluations cannot use a warm answer as seal evidence.
use std::sync::Arc;

use super::engine::{self, Kind, Mode};
use super::recording::{Footprint, Recording};
use super::{MemoDisclosure, Pinned, PinnedCore, ReadHead, Reads};
use crate::home::Call;
use crate::{Error, Work};
use worth_id::EntityId;
use worth_query_decl::lowering::{
    AnswerRef, Declares, Entity, FieldPolicy, FieldType, WorthAnswer, WorthApprovalCase,
    WorthEntity, WorthRow,
};
use worth_query_decl::{lowering::ProducerDecl, EntityRef};
use worth_relational::{ActionPlan, CaseReview};
use worth_value::Value;

use worth_query_runtime::CaseOutput;

impl<'read, P, W> Reads<'read, P, W> {
    /// Seal the typed projection for this call. The derived field declarations
    /// identify every answer citation, in slot order.
    ///
    /// ```
    /// use worth_query_decl::{
    ///     worth_program, Ability, BranchAuthorization, EntityRef, QuorumExpr, RebacPolicy,
    ///     WorthAction, WorthApprovalCase, WorthEntity,
    /// };
    /// use worth_query_host::{CaseOutput, Reads, Error, ReadSource};
    ///
    /// #[derive(WorthEntity)]
    /// #[worth(name = "shop.item")]
    /// pub struct Item { price: i64, note: u64 }
    /// #[derive(WorthEntity)]
    /// #[worth(name = "shop.quote")]
    /// pub struct Quote { price: i64 }
    /// #[derive(WorthApprovalCase)]
    /// #[worth(name = "shop.quote_of", reads(Item::PRICE), subject = Item, output = Quote)]
    /// pub struct QuoteOf;
    /// const ONE: QuorumExpr = QuorumExpr::AtLeast {
    ///     count: std::num::NonZeroU8::MIN,
    ///     ability: Ability::Approve,
    ///     distinct_from_authors: true,
    /// };
    /// #[derive(WorthAction)]
    /// #[worth(name = "shop.sell", subject = item, writes(Item), quorum = ONE, approves = QuoteOf)]
    /// pub struct Sell { pub item: EntityRef<Item> }
    /// worth_program! {
    ///     pub struct Shop;
    ///     name: "shop", declare: [Item, Sell],
    ///     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    /// }
    /// fn produce<'r>(
    ///     reads: &Reads<'r, Shop, QuoteOf>,
    ///     item: EntityRef<Item>,
    /// ) -> Result<CaseOutput<'r, Quote>, Error> {
    ///     let price = reads.field(item, Item::PRICE)?
    ///         .present().ok_or_else(|| Error::not_found_entity(item.id()))?;
    ///     Ok(reads.case(Quote { price }))
    /// }
    /// ```
    pub fn case<C: WorthEntity>(&self, row: C) -> CaseOutput<'read, C> {
        worth_query_runtime::case_output_from_confined(row)
    }
}

impl<P, W: WorthApprovalCase> Reads<'_, P, W> {
    /// Cite a disclosed, supplied, current answer. Declare its subject
    /// field in the case producer's reads.
    pub fn answer_ref<A: WorthAnswer>(&self, row: EntityRef<A>) -> Result<AnswerRef<A>, Error>
    where
        P: Declares<Entity, A>,
    {
        self.inner.call.read(|| {
            self.inner.admit(A::ROW_NAME)?;
            let pinned = self.inner.snapshot.pinned()?;
            pinned.read(|view| {
                current(pinned, view, row.id(), self.inner.call.work)?;
                Ok(AnswerRef::from_value(&Value::Entity(row.id()))?)
            })
        })
    }
}

fn current(
    pinned: &Pinned,
    view: &worth_relational::ReadView,
    row: EntityId,
    work: &Work,
) -> Result<super::answer::Inspected, Error> {
    let found =
        super::answer::inspect(pinned, view, row, work)?.ok_or(Error::not_found_entity(row))?;
    if !found
        .verdict
        .citable(worth_query_runtime::asking_value(&found.asking).is_some())
    {
        return Err(worth_relational::Error::StalePlan(
            worth_relational::StalePlanReason::EvidenceChanged,
        )
        .into());
    }
    Ok(found)
}

impl<P> ReadHead<P> {
    pub(crate) fn evaluate_case<W: WorthApprovalCase>(
        &self,
        producer: ProducerDecl,
        action: ActionPlan,
        input: &[Option<Value>],
        mut seal: Option<&mut worth_relational::Tx>,
        produce: impl for<'read> Fn(
            &Reads<'read, P, W>,
            EntityRef<W::Subject>,
        ) -> Result<CaseOutput<'read, W::Output>, Error>,
    ) -> Result<CaseReview, Error> {
        let subject = EntityRef::<W::Subject>::new(action.entity())?;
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
                let confined = Reads::new(Recording {
                    call,
                    snapshot: &snapshot,
                    reads: &reads,
                });
                let case = produce(&confined, subject)?;
                evaluated = Some(worth_query_runtime::case_output_into_row(case).into_slots()?);
                // The slots stay typed here. Nothing keeps this answer.
                Ok(Value::Bool(true))
            };
            engine.execute(at, Some(kind), &mut evaluate, left)?;
            Ok(((), None))
        })?;
        let slots = evaluated.ok_or(worth_relational::Error::StalePlan(
            worth_relational::StalePlanReason::EvidenceChanged,
        ))?;
        let mut deadline = match W::Output::ENTITY.deadline() {
            Some((index, _)) => match slots.get(usize::from(index)) {
                Some(Some(Value::Timestamp(end))) => Some(*end),
                Some(None) => None,
                _ => {
                    return Err(worth_relational::Error::StalePlan(
                        worth_relational::StalePlanReason::EvidenceChanged,
                    )
                    .into())
                }
            },
            None => None,
        };
        let mut ids = Vec::new();
        let mut answers = Vec::new();
        for (field, slot) in W::Output::FIELDS.iter().zip(&slots) {
            if !field.is_answer_ref() || slot.is_none() {
                continue;
            }
            let Some(Value::Entity(row)) = slot else {
                return Err(worth_relational::Error::StalePlan(
                    worth_relational::StalePlanReason::EvidenceChanged,
                )
                .into());
            };
            let layout = pinned.core.lowered.layout(row.table())?;
            if !reads.rows.contains(&layout.name()) {
                return Err(worth_query_runtime::error_from_inner(
                    worth_query_runtime::ErrorInner::OutsideFootprint {
                        reading: reads.recipe,
                        row: layout.name(),
                        reduction: None,
                    },
                ));
            }
            // A decoded or previously issued citation grants no standing.
            let found = current(pinned, view, *row, &work)?;
            let value = worth_query_runtime::asking_value(&found.asking).ok_or(
                worth_relational::Error::StalePlan(
                    worth_relational::StalePlanReason::EvidenceChanged,
                ),
            )?;
            let (identity, until) = found.line.reference()?;
            ids.push(worth_id::derive(
                worth_id::Domain::ActionPlan,
                &[
                    b"case-answer",
                    &identity,
                    value.as_bytes(),
                    worth_query_runtime::asking_family(&found.asking).as_bytes(),
                ],
            ));
            deadline = deadline.into_iter().chain(until).min();
            answers.push(found.verdict);
            if let Some(tx) = seal.as_deref_mut() {
                let below = self.inner.rests_on(&found.reads, &work)?;
                tx.require_answer_line(found.line, below);
            }
        }
        let names = W::Output::FIELDS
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
