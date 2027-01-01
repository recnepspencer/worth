//! A quorum re-evaluates its installed read on the transaction view. A
//! durable citation also requires current evidence through publication.
use super::engine::{self, Mode};
use super::{MemoDisclosure, Pinned, ReadHead, Reads};
use crate::{Error, Work};
use worth_id::EntityId;
use worth_query_decl::lowering::{
    AnswerRef, Declares, Entity, FieldPolicy, FieldType, ProgramScope, WorthAnswer, WorthEntity,
    WorthRow,
};
use worth_query_decl::EntityRef;
use worth_relational::{ActionPlan, CaseReview};
use worth_value::Value;

impl<P> Reads<'_, P> {
    /// Cite a disclosed, supplied, current answer.
    pub fn answer_ref<A: WorthAnswer>(&self, row: EntityRef<A>) -> Result<AnswerRef<A>, Error>
    where
        P: Declares<Entity, A>,
    {
        // A citation can retire through history even when its row is unchanged.
        self.inner.call.evidence.borrow_mut().incomplete = true;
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

impl<P: ProgramScope> ReadHead<P> {
    pub(crate) fn evaluate_case<W: crate::Read<P, Output: WorthEntity>>(
        &self,
        request: W,
        action: ActionPlan,
        input: &[Option<Value>],
        mut seal: Option<&mut worth_relational::Tx>,
    ) -> Result<CaseReview, Error> {
        let pinned = &self.inner.pinned;
        let disclosure = MemoDisclosure::capture(pinned)?;
        let view = &disclosure.view;
        let work = pinned.core.review_work();
        let producer = W::PRODUCER;
        let question = super::asking::encoded::<W>(&request)?;
        let settled = engine::answer(pinned, &work, &question, Mode::Private { answering: false })?;
        let slots = super::native::output(super::asking::decoded::<W>(&settled.cached.value)?)
            .into_slots()?;
        view.collect_deadlines(&settled.cached.deadline_sources)?;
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
            (
                producer.name(),
                producer.version(),
                settled.cached.reads.reads(),
            ),
            (slots, names),
            (ids, answers, deadline),
        )?)
    }
}
