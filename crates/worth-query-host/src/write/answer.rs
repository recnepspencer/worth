//! The asking transaction owns the only write to an answer and its basis.
//! Supplying the value later, by a person or a job, is one path: the row must
//! still be open on the writer's own head, the commit must leave everything
//! the question read alone, and the home's check must admit the value.
use std::sync::Arc;

use super::{Draft, DraftCore};
use crate::home::{read_part, BoundPart, Fenced};
use crate::read::{column_of, inspect_answer, Asking, PinnedCore};
use crate::schema::answer_aspect;
use crate::{Error, PinnedSnapshot, Standing, Work};
use worth_id::EntityId;
use worth_query_decl::{
    encode_atomic, Declares, Entity, EntityRef, FamilyAnswer, FamilyPart, JobAnswered, PartKey,
    Person, Producer, PurposeId, QuestionOf, WorthAnswer, Writes,
};
use worth_relational::{MemoWitness, SupplyRight};
use worth_value::{decode_admitted, BlobRef, DecodeBudget, RawBytes, Value, ValueKind};

/// Identity of a newly asked question. Holding this receipt grants no
/// standing on a later revision, and only the draft that asked can
/// dispatch it.
pub struct Asked<A: WorthAnswer> {
    row: EntityRef<A>,
    question: RawBytes,
    blobs: Vec<BlobRef>,
    witnesses: Arc<std::collections::BTreeSet<MemoWitness>>,
}

impl<A: WorthAnswer> Asked<A> {
    pub fn row(&self) -> EntityRef<A> {
        self.row
    }

    /// The canonical column of the question's output, as its answerer is
    /// given it; empty for an answer the question computed.
    #[doc(hidden)]
    pub fn question(&self) -> &RawBytes {
        &self.question
    }
}

/// An open question one attempt is supplying the value of, with the parts
/// bound to it so far, and the budget its check judges them within.
#[doc(hidden)]
pub struct Supplying<A: WorthAnswer> {
    row: EntityRef<A>,
    asking: Asking,
    parts: Vec<BoundPart>,
    work: Work,
}

impl<A: WorthAnswer> Supplying<A> {
    pub fn row(&self) -> EntityRef<A> {
        self.row
    }

    /// The canonical column of the question as it was asked.
    pub fn question(&self) -> &[u8] {
        self.asking.question.as_bytes()
    }

    pub fn decode_question(&self) -> Result<QuestionOf<A>, Error> {
        Ok(decode_admitted(self.question(), DecodeBudget::STORED)?)
    }
}

impl<P, W> Draft<'_, P, W> {
    fn question_basis(&self) -> Result<PinnedSnapshot<P>, Error> {
        let core = self.inner.core;
        let view = self.inner.view;
        let fenced = Fenced {
            posture: view.posture()?.into(),
            view: view.revision(view.commit())?,
        };
        Ok(PinnedSnapshot::previewed(
            (core, core.rel.blobs().clone()),
            fenced,
            view.audience().into(),
            worth_relational::AttemptScope::Rehearsal,
        ))
    }

    /// Ask about the action's subject on this attempt's parent.
    /// The final settled candidate must leave its recorded inputs intact.
    pub fn ask<A: WorthAnswer>(&mut self, subject: EntityRef<A::Subject>) -> Result<Asked<A>, Error>
    where
        W: Writes<A>,
        P: Declares<Entity, A> + Declares<Entity, A::Subject> + Declares<Producer, A::Question>,
    {
        let view = self.inner.view;
        if !view.exists(subject.id())? {
            return Err(Error::NotFound(subject.id()));
        }
        if self.inner.core.program.entity(A::ENTITY.name()) != Some(&A::ENTITY) {
            return Err(Error::Undeclared {
                name: A::ENTITY.name(),
            });
        }
        let observation = self.question_basis()?.observe_question::<A>(subject)?;
        let layout = self.inner.core.lowered.layout(A::ENTITY.table())?;
        let witnesses: Vec<_> = observation.witnesses.iter().map(|w| w.entity).collect();
        let key = encode_atomic(&(
            view.commit().to_bytes(),
            (view.branch().get(), subject.id()),
        ))?;
        let Value::Bytes(bytes) = key else {
            return Err(Error::ReleaseUnavailable);
        };
        let tx = &mut self.inner.tx;
        let id = tx.field_writes().insert_witnessed(
            layout.table,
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
        let mut writes = tx.field_writes();
        writes.put(id, layout.aspect_of(0)?, vec![Value::Entity(subject.id())])?;
        writes.put(id, answer_aspect(layout.name), payload)?;
        writes.put(id, stamp, vec![encode_atomic(&line.evidence_stamp())?])?;
        self.inner.log.wrote(layout.name);
        self.inner.log.fields.created.insert(id);
        Ok(Asked {
            row: EntityRef::new(id)?,
            question: observation.question.0,
            blobs: observation.question.1,
            witnesses: observation.witnesses,
        })
    }

    /// Supplies the value a person gives the question `row` asked. It lands
    /// only while the question stands on the head this attempt commits to and
    /// still waits: an edit that was made and undone since closes it too
    /// ([`Error::AnswerClosed`]). The home's check judges the value first
    /// ([`HomeBuilder::admit_answer`](crate::HomeBuilder::admit_answer)). The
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
    pub fn supplying<A: WorthAnswer<Supplier = JobAnswered>>(
        &mut self,
        grant: &crate::PlatformRecordGrant<P>,
        row: EntityRef<A>,
    ) -> Result<Supplying<A>, Error>
    where
        W: Writes<A>,
        P: Declares<Entity, A>,
    {
        grant.require::<worth_query_decl::JobRun>(self.inner.core)?;
        self.open_question(row, SupplyRight::Asked)
    }

    /// Binds one upload to its coordinate beneath the answer being supplied.
    #[doc(hidden)]
    pub fn supply_part<C: FamilyPart<Permit = JobAnswered>>(
        &mut self,
        grant: &crate::PlatformRecordGrant<P>,
        open: &mut Supplying<C::Owner>,
        (key, metadata): (C::Key, C::Metadata),
        ticket: crate::StagedBlobId,
    ) -> Result<C, Error>
    where
        P: Declares<Entity, C>,
        W: Writes<C::Owner>,
    {
        grant.require::<worth_query_decl::JobRun>(self.inner.core)?;
        let slots = C::metadata_slots(open.row, key, metadata)?;
        let coordinate = key.coordinate();
        let id = self
            .inner
            .insert_part::<C>(open.row.id(), coordinate, slots)?;
        let blob = self.inner.attach_blob(id, C::PAYLOAD, ticket)?;
        // The upload's own limits bound it. The budget the question opened
        // is left to the check, which reads only the parts it must judge.
        let work = self.inner.core.admission_work();
        read_part::<C::Payload>(self.inner.core.rel.blobs(), blob, &work)?;
        open.parts.push(BoundPart {
            key: coordinate,
            blob,
        });
        self.row(id)
    }

    /// Judges the value with everything bound to it, then writes it.
    #[doc(hidden)]
    pub fn supply_answer<A: WorthAnswer<Supplier = JobAnswered>>(
        &mut self,
        grant: &crate::PlatformRecordGrant<P>,
        open: Supplying<A>,
        value: &A::Value,
        directory: RawBytes,
    ) -> Result<(), Error>
    where
        W: Writes<A>,
        P: Declares<Entity, A>,
    {
        grant.require::<worth_query_decl::JobRun>(self.inner.core)?;
        self.settle_answer(open, value, directory)
    }

    /// Whether the answer owning a family stands on this attempt's parent,
    /// and its directory, as [`PinnedSnapshot::answer_family`] tells.
    #[doc(hidden)]
    pub fn answer_family<A: FamilyAnswer>(
        &self,
        row: EntityRef<A>,
    ) -> Result<Option<(bool, RawBytes)>, Error>
    where
        P: Declares<Entity, A>,
    {
        self.question_basis()?.answer_family(row)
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
        Ok(Supplying {
            row,
            asking,
            parts: Vec::new(),
            work,
        })
    }

    fn settle_answer<A: WorthAnswer>(
        &mut self,
        open: Supplying<A>,
        value: &A::Value,
        directory: RawBytes,
    ) -> Result<(), Error> {
        let Supplying {
            row,
            mut asking,
            parts,
            work,
        } = open;
        asking.family = directory;
        let value = column_of(value)?;
        self.inner
            .settle_answer(row.id(), (asking, value), &parts, &work)
    }

    /// The source field of every blob the question hands over, in the
    /// question's own order, once both the asker and `agent` acting for
    /// `purpose` may read it there. Refuses a question another draft asked.
    #[doc(hidden)]
    pub fn asked_inputs<A: WorthAnswer>(
        &mut self,
        asked: &Asked<A>,
        agent: EntityId,
        purpose: PurposeId,
    ) -> Result<Vec<crate::EffectInput>, Error> {
        self.inner.asked_inputs(
            (asked.row.id(), &asked.blobs, &asked.witnesses),
            agent,
            purpose,
        )
    }

    /// Require an unbroken, supplied answer through publication.
    pub fn rely_on<A: WorthAnswer>(&mut self, row: EntityRef<A>) -> Result<A::Value, Error>
    where
        P: Declares<Entity, A> + Declares<Producer, A::Question>,
    {
        let pin = self.question_basis()?;
        let Some(Standing::Current(answer)) = pin.standing(row)? else {
            return Err(Error::NotFound(row.id()));
        };
        let below = pin
            .inner
            .rests_on(&answer.reads, &self.inner.core.review_work())?;
        self.inner.tx.require_answer_line(*answer.line, below);
        Ok(answer.value)
    }
}

impl DraftCore<'_> {
    /// Requires `row` open for its value on this attempt's parent and
    /// untouched by what the attempt goes on to write.
    fn open_question(
        &mut self,
        pin: &PinnedCore,
        row: EntityId,
        right: SupplyRight,
        work: &Work,
    ) -> Result<Asking, Error> {
        let pinned = pin.pinned()?;
        let found = pinned
            .read(|view| inspect_answer(pinned, view, row, work))?
            .ok_or(Error::NotFound(row))?;
        if !found.is_open() {
            return Err(Error::AnswerClosed(row));
        }
        self.tx.supply_witnessed(row, right)?;
        let below = pin.rests_on(&found.reads, work)?;
        self.tx.require_answer_line(found.line, below);
        Ok(found.asking)
    }

    fn settle_answer(
        &mut self,
        row: EntityId,
        (mut asking, value): (Asking, RawBytes),
        parts: &[BoundPart],
        work: &Work,
    ) -> Result<(), Error> {
        let layout = self.core.lowered.layout(row.table())?;
        self.core.installed.answers.run(
            layout.name,
            (asking.question.as_bytes(), value.as_bytes()),
            (parts, self.core.rel.blobs()),
            work,
        )?;
        asking.value = Some(value);
        let payload = asking.encode()?;
        (self.tx.field_writes()).put(row, answer_aspect(layout.name), payload)?;
        self.log.wrote(layout.name);
        Ok(())
    }

    fn asked_inputs(
        &mut self,
        (row, blobs, witnesses): (
            EntityId,
            &[BlobRef],
            &std::collections::BTreeSet<MemoWitness>,
        ),
        agent: EntityId,
        purpose: PurposeId,
    ) -> Result<Vec<crate::EffectInput>, Error> {
        if !self.log.fields.created.contains(&row) {
            return Err(Error::AnswerClosed(row));
        }
        let mut sources = Vec::new();
        if !blobs.is_empty() {
            let read: std::collections::BTreeSet<_> = witnesses.iter().map(|w| w.entity).collect();
            for entity in read {
                self.blob_fields(entity, &mut sources)?;
            }
        }
        let mut inputs = Vec::with_capacity(blobs.len());
        for blob in blobs {
            let Some((entity, aspect, _)) = sources.iter().find(|(_, _, held)| held == blob) else {
                return Err(Error::unsupported(
                    "question output",
                    "a question hands over only blobs held by fields it read",
                ));
            };
            inputs.push(self.tx.effect_input(*entity, *aspect, agent, purpose)?);
        }
        Ok(inputs)
    }

    /// Every attachment of `entity` the asker is shown on its own basis.
    fn blob_fields(
        &self,
        entity: EntityId,
        found: &mut Vec<(EntityId, worth_id::SchemaAspectId, BlobRef)>,
    ) -> Result<(), Error> {
        let Ok(layout) = self.core.lowered.layout(entity.table()) else {
            return Ok(());
        };
        for (at, field) in layout.fields.iter().enumerate() {
            if field.shape().kind() != ValueKind::Blob {
                continue;
            }
            let aspect = layout.aspect_of(at)?;
            let cell = self.view.get(entity, aspect)?;
            if let Some(Value::Blob(blob)) = cell.as_ref().and_then(|c| c.field(0)?.value()) {
                found.push((entity, aspect, **blob));
            }
        }
        Ok(())
    }
}

impl crate::home::Core {
    /// The publication fence of a dispatched question. Its answer row must
    /// stand open at the origin's head for the worker and for the requester,
    /// each covering everything the question read, so the worker is never
    /// told something the requester may no longer see, nor the reverse.
    pub(crate) fn effect_fence(
        self: &Arc<Self>,
        tx: &mut worth_relational::Tx,
        question: crate::EffectQuestion,
        row: EntityId,
    ) -> Result<worth_relational::EffectFence, Error> {
        let now = self.now()?;
        let work = self.admission_work();
        let mut evidence = None;
        for view in tx.effect_views(&question, now)?.into_iter().flatten() {
            let reader = view.audience().into();
            let fenced = Fenced {
                posture: view.posture()?.into(),
                view,
            };
            let source = (self, self.rel.blobs().clone());
            let pin = PinnedCore::previewed(
                source,
                fenced,
                reader,
                worth_relational::AttemptScope::Rehearsal,
            );
            let pinned = pin.pinned()?;
            let found = pinned.read(|view| inspect_answer(pinned, view, row, &work))?;
            let Some(found) = found.filter(|found| found.is_open()) else {
                evidence = None;
                break;
            };
            let held = evidence.get_or_insert_with(|| worth_relational::EffectEvidence {
                line: found.line,
                witnesses: found.witnesses,
                below: Vec::new(),
            });
            held.below.extend(pin.rests_on(&found.reads, &work)?);
        }
        work.require_running()?;
        Ok(tx.effect_fence(question, evidence, now)?)
    }
}
