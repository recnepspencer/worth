//! The asking transaction owns the only write to an answer and its basis.
//! Supplying the value later, by a person or a job, is one path: the row must
//! still be open on the writer's own head, the commit must leave everything
//! the question read alone, and the home's check must admit the value.
use std::sync::Arc;

use super::{Draft, DraftCore};
use crate::home::{read_part, BoundPart, Fenced};
use crate::read::{column_of, inspect_answer, Asking, PinnedCore};
use crate::{Error, ReadHead};
use worth_id::EntityId;
use worth_query_decl::lowering::{
    encode_atomic, Declares, Entity, FamilyAnswer, FamilyPart, JobAnswered, PartKey, Person,
    Producer, WorthAnswer, WriteTarget, Writes,
};
use worth_query_decl::{EntityRef, PurposeId};
use worth_query_settle::answer_aspect;
use worth_relational::{MemoWitness, RecordedReads, SupplyRight};
use worth_value::{BlobRef, RawBytes, Value, ValueKind};

/// Identity of a newly asked question. Holding this receipt grants no
/// standing on a later revision, and only the draft that asked can
/// dispatch it.
pub struct Asked<A: WorthAnswer> {
    row: EntityRef<A>,
    binding: (EntityId, [u8; 32]),
    question: RawBytes,
    blobs: Vec<BlobRef>,
    witnesses: Arc<std::collections::BTreeSet<MemoWitness>>,
    reads: Vec<Arc<RecordedReads>>,
}

impl<A: WorthAnswer> Asked<A> {
    pub fn row(&self) -> EntityRef<A> {
        self.row
    }

    /// Identity of the subject and exact evidence stored by this ask.
    #[doc(hidden)]
    pub fn binding(&self) -> (EntityId, [u8; 32]) {
        self.binding
    }

    /// The canonical column of the question's output, as its answerer is
    /// given it; empty for an answer the question computed.
    pub(crate) fn question(&self) -> &RawBytes {
        &self.question
    }
}

use worth_query_runtime::Supplying;

impl<P: worth_query_decl::lowering::ProgramScope, W> Draft<'_, P, W> {
    fn question_basis(&self) -> Result<ReadHead<P>, Error> {
        let core = self.inner.core;
        let view = self.inner.view;
        let fenced = Fenced {
            posture: view.posture()?.into(),
            view: view.revision(view.commit())?,
        };
        Ok(ReadHead::previewed(
            (core, core.rel.blobs().clone()),
            fenced,
            view.audience().into(),
            worth_relational::AttemptScope::Rehearsal,
        ))
    }

    /// Ask about the action's subject on this attempt's parent.
    /// The final settled candidate must leave its recorded inputs intact.
    pub fn request_answer<T: WriteTarget<Row: WorthAnswer>>(
        &mut self,
        subject: EntityRef<<T::Row as WorthAnswer>::Subject>,
    ) -> Result<Asked<T::Row>, Error>
    where
        W: Writes<T>,
        P: Declares<Entity, T::Row>
            + Declares<Entity, <T::Row as WorthAnswer>::Subject>
            + Declares<Producer, <T::Row as WorthAnswer>::Question>,
    {
        self.record_question::<T::Row>(subject)
    }

    fn record_question<A: WorthAnswer>(
        &mut self,
        subject: EntityRef<A::Subject>,
    ) -> Result<Asked<A>, Error>
    where
        P: Declares<Entity, A> + Declares<Entity, A::Subject> + Declares<Producer, A::Question>,
    {
        let view = self.inner.view;
        if self.inner.log.fields.created.contains(&subject.id()) {
            return Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::UnbornQuestionSubject(subject.id()),
            ));
        }
        if !view.exists(subject.id())? {
            return Err(Error::not_found_entity(subject.id()));
        }
        if self.inner.core.program.entity(A::ENTITY.name()) != Some(&A::ENTITY) {
            return Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::Undeclared {
                    name: A::ENTITY.name(),
                },
            ));
        }
        let observation = self.question_basis()?.observe_question::<A>(subject)?;
        let layout = self.inner.core.lowered.layout(A::ENTITY.table())?;
        let witnesses: Vec<_> = observation.witnesses.iter().map(|w| w.entity).collect();
        let key = encode_atomic(&(
            view.commit().to_bytes(),
            (view.branch().get(), subject.id()),
        ))?;
        let Value::Bytes(bytes) = key else {
            return Err(Error::release_unavailable());
        };
        let tx = &mut self.inner.tx;
        let id = tx.field_writes().insert_witnessed(
            layout.table(),
            bytes.as_bytes(),
            &witnesses,
            Some(subject.id()),
        )?;
        let stamp = layout.aspect_of(1)?;
        let line = view.record_answer_line(
            (id, stamp),
            observation.reads.clone(),
            &observation.deadlines,
        )?;
        tx.require_answer_line(line.clone(), observation.below.clone());
        let payload = observation.encode(&line, view)?;
        let binding = (subject.id(), evidence::digest(&payload)?);
        let mut writes = tx.field_writes();
        writes.put(id, layout.aspect_of(0)?, vec![Value::Entity(subject.id())])?;
        writes.put(id, answer_aspect(layout.name()), payload)?;
        writes.put(id, stamp, vec![encode_atomic(&line.evidence_stamp())?])?;
        self.inner
            .log
            .wrote(layout.name(), self.inner.active_action);
        self.inner.log.fields.born(id);
        Ok(Asked {
            binding,
            row: EntityRef::new(id)?,
            question: observation.question.0,
            blobs: observation.question.1,
            witnesses: observation.witnesses,
            reads: std::iter::once(observation.reads)
                .chain(observation.below)
                .collect(),
        })
    }

    /// Supplies the value a person gives the question `row` asked. It lands
    /// only while the question stands on the head this attempt commits to and
    /// still waits: an edit that was made and undone since closes it too
    /// (`Error::is_answer_closed()`). The home's check judges the value first
    /// (`HomeBuilder::admit_answer`). The
    /// action acts on `row` or on the row's subject, and its writer holds
    /// `Write` on that subject.
    pub fn answer<A>(&mut self, row: EntityRef<A>, value: A::Value) -> Result<(), Error>
    where
        A: WorthAnswer<Supplier = Person>,
        W: Writes<A>,
        P: Declares<Entity, A>,
    {
        let open = self.open_question(row, SupplyRight::Own)?;
        self.settle_answer(open, &value, RawBytes::from_array(&[]))
    }

    /// Opens the question an external answerer was asked, on the asker's
    /// right to have it answered. Only the holder of the answer's permit can.
    #[doc(hidden)]
    pub(crate) fn supplying_inner<A: WorthAnswer<Supplier = JobAnswered>>(
        &mut self,
        grant: &worth_query_runtime::PlatformRecordGrant<P>,
        row: EntityRef<A>,
    ) -> Result<Supplying<A>, Error>
    where
        W: Writes<A>,
        P: Declares<Entity, A>,
    {
        grant.require::<worth_query_decl::lowering::JobRun>(self.inner.core)?;
        self.open_question(row, SupplyRight::Asked)
    }

    /// Binds one upload to its coordinate beneath the answer being supplied.
    #[doc(hidden)]
    pub(crate) fn supply_part_inner<C: FamilyPart<Permit = JobAnswered>>(
        &mut self,
        grant: &worth_query_runtime::PlatformRecordGrant<P>,
        open: &mut Supplying<C::Owner>,
        (key, metadata): (<C as FamilyPart>::Key, C::Metadata),
        ticket: crate::StagedBlobId,
    ) -> Result<C, Error>
    where
        P: Declares<Entity, C>,
        W: Writes<C::Owner>,
    {
        grant.require::<worth_query_decl::lowering::JobRun>(self.inner.core)?;
        let slots = C::metadata_slots(open.row(), key, metadata)?;
        let coordinate = key.coordinate();
        let id = self
            .inner
            .insert_part::<C>(open.row().id(), coordinate, slots)?;
        let blob = self.inner.attach_blob(id, C::PAYLOAD, ticket)?;
        // The upload's own limits bound it. The budget the question opened
        // is left to the check, which reads only the parts it must judge.
        let work = self.inner.core.admission_work();
        read_part::<C::Payload>(self.inner.core.rel.blobs(), blob, &work)?;
        worth_query_runtime::supplying_push_part(
            open,
            BoundPart {
                key: coordinate,
                blob,
            },
        );
        self.inner.row(id)
    }

    /// Judges the value with everything bound to it, then writes it.
    #[doc(hidden)]
    pub(crate) fn supply_answer_inner<A: WorthAnswer<Supplier = JobAnswered>>(
        &mut self,
        grant: &worth_query_runtime::PlatformRecordGrant<P>,
        open: Supplying<A>,
        value: &A::Value,
        directory: RawBytes,
    ) -> Result<(), Error>
    where
        W: Writes<A>,
        P: Declares<Entity, A>,
    {
        grant.require::<worth_query_decl::lowering::JobRun>(self.inner.core)?;
        self.settle_answer(open, value, directory)
    }

    pub(crate) fn answer_family_inner<A: FamilyAnswer>(
        &self,
        row: EntityRef<A>,
    ) -> Result<Option<(bool, RawBytes)>, Error>
    where
        P: Declares<Entity, A>,
    {
        self.question_basis()?.answer_family_inner(row)
    }

    fn open_question<A: WorthAnswer>(
        &mut self,
        row: EntityRef<A>,
        right: SupplyRight,
    ) -> Result<Supplying<A>, Error>
    where
        P: Declares<Entity, A>,
    {
        let work = self.inner.core.admission_work();
        let pin = self.question_basis()?;
        let asking = self
            .inner
            .open_question(&pin.inner, row.id(), right, &work)?;
        Ok(worth_query_runtime::supplying_new(row, asking, work))
    }

    fn settle_answer<A: WorthAnswer>(
        &mut self,
        open: Supplying<A>,
        value: &A::Value,
        directory: RawBytes,
    ) -> Result<(), Error> {
        let (row, mut asking, parts, work) = worth_query_runtime::supplying_into_parts(open);
        worth_query_runtime::asking_set_family(&mut asking, directory);
        let value = column_of(value)?;
        self.inner
            .settle_answer(row.id(), (asking, value), &parts, &work)
    }

    /// The source field of every blob the question hands over, in the
    /// question's own order, once both the asker and `agent` acting for
    /// `purpose` may read it there. Refuses a question another draft asked.
    pub(crate) fn asked_inputs_inner<An: WorthAnswer>(
        &mut self,
        asked: &Asked<An>,
        agent: EntityId,
        purpose: PurposeId,
    ) -> Result<Vec<worth_relational::EffectInput>, Error> {
        self.inner.asked_inputs(
            (asked.row.id(), &asked.blobs, &asked.witnesses),
            &asked.reads,
            agent,
            purpose,
        )
    }

    /// Observe the current answer on this attempt's parent, including
    /// absence. A new posting before publication retries the attempt.
    pub fn current_answer<A: WorthAnswer>(
        &mut self,
        subject: EntityRef<A::Subject>,
    ) -> Result<Option<crate::StandingAnswer<A>>, Error>
    where
        P: Declares<Entity, A> + Declares<Producer, A::Question>,
    {
        let (answer, reads, deadline) = self.question_basis()?.recorded_current::<A>(subject)?;
        self.inner.tx.observe_answers(&reads)?;
        if let Some(end) = deadline {
            self.inner.tx.require_before(end);
        }
        Ok(answer)
    }

    /// Read a supplied value and automatically require its complete
    /// evidence line and earliest deadline through publication.
    pub fn read_answer<A: WorthAnswer>(&mut self, row: EntityRef<A>) -> Result<A::Value, Error>
    where
        P: Declares<Entity, A> + Declares<Producer, A::Question>,
    {
        let pin = self.question_basis()?;
        let Some(answer) = pin.standing_detail(row)? else {
            return Err(Error::not_found_entity(row.id()));
        };
        let below = pin
            .inner
            .rests_on(&answer.reads, &self.inner.core.review_work())?;
        self.inner.tx.require_answer_line(*answer.line, below);
        Ok(answer.value)
    }
}

mod evidence;
pub(crate) use evidence::effect_fence;

/// Supplier selected by a question declaration. The implementation is emitted
/// in the program, so worker resources never become a host dependency.
// v2-guard: law-trait
pub trait SuppliedQuestion<P: worth_query_decl::lowering::ProgramScope, W>: Sized {
    type Request;
    type Receipt;
    type Refusal: From<Error>;
    fn request(
        draft: &mut Draft<'_, P, W>,
        resources: &P::Resources,
        input: Self::Request,
    ) -> Result<Self::Receipt, Self::Refusal>;
}
