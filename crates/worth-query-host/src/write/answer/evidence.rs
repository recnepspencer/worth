use super::{
    answer_aspect, inspect_answer, Arc, Asking, BlobRef, BoundPart, DraftCore, EntityId, Error,
    Fenced, MemoWitness, PinnedCore, PurposeId, RawBytes, SupplyRight, Value, ValueKind, Work,
};

impl DraftCore<'_> {
    /// Requires `row` open for its value on this attempt's parent and
    /// untouched by what the attempt goes on to write.
    pub(super) fn open_question(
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

    pub(super) fn settle_answer(
        &mut self,
        row: EntityId,
        (mut asking, value): (Asking, RawBytes),
        parts: &[BoundPart],
        work: &Work,
    ) -> Result<(), Error> {
        let layout = self.core.lowered.layout(row.table())?;
        self.core.installed.answers.run(
            layout.name(),
            (asking.question.as_bytes(), value.as_bytes()),
            (parts, self.core.rel.blobs()),
            work,
        )?;
        asking.value = Some(value);
        let payload = asking.encode()?;
        (self.tx.field_writes()).put(row, answer_aspect(layout.name()), payload)?;
        self.log.wrote(layout.name());
        Ok(())
    }

    pub(super) fn asked_inputs(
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
        for (at, field) in layout.fields().iter().enumerate() {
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
