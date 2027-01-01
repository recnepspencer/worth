use super::{
    answer_aspect, inspect_answer, Arc, Asking, BlobRef, BoundPart, DraftCore, EntityId, Error,
    Fenced, MemoWitness, PinnedCore, PurposeId, RawBytes, SupplyRight, Value, ValueKind,
};
use worth_exec::Work;
use worth_relational::{FieldSelection, RecordedRead, RecordedReads};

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
            .ok_or(Error::not_found_entity(row))?;
        if !found.is_open() {
            return Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::AnswerClosed(row),
            ));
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
            (
                worth_query_runtime::asking_question(&asking).as_bytes(),
                value.as_bytes(),
            ),
            (parts, self.core.rel.blobs()),
            work,
        )?;
        worth_query_runtime::asking_set_value(&mut asking, Some(value));
        let payload = asking.encode()?;
        (self.tx.field_writes()).put(row, answer_aspect(layout.name()), payload)?;
        self.log.wrote(layout.name(), self.active_action);
        Ok(())
    }

    pub(super) fn asked_inputs(
        &mut self,
        (row, blobs, witnesses): (
            EntityId,
            &[BlobRef],
            &std::collections::BTreeSet<MemoWitness>,
        ),
        reads: &[Arc<RecordedReads>],
        agent: EntityId,
        purpose: PurposeId,
    ) -> Result<Vec<worth_relational::EffectInput>, Error> {
        if !self.log.fields.created.contains(&row) {
            return Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::AnswerClosed(row),
            ));
        }
        let mut sources = Vec::new();
        if !blobs.is_empty() {
            let read: std::collections::BTreeSet<_> = witnesses.iter().map(|w| w.entity).collect();
            for &entity in &read {
                self.blob_fields(entity, None, &mut sources)?;
            }
            // A witnessed row contributes its witnesses to disclosure, but
            // the attachment belongs to the row the question actually read.
            // Keep ordinary sources first when both hold the same bytes.
            for recorded in reads.iter().flat_map(|r| r.reads()) {
                if let RecordedRead::Row { row, aspects } = recorded
                    && !read.contains(row)
                {
                    self.blob_fields(*row, Some(aspects), &mut sources)?;
                }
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
        selection: Option<&FieldSelection>,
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
            if matches!(selection, Some(FieldSelection::Fields(fields)) if !fields.contains(&aspect))
            {
                continue;
            }
            let cell = self.view.get(entity, aspect)?;
            if let Some(Value::Blob(blob)) = cell.as_ref().and_then(|c| c.field(0)?.value()) {
                found.push((entity, aspect, **blob));
            }
        }
        Ok(())
    }
}

/// Commit to the actual encoded ask (branch, asker, basis, deadline,
/// question and all recorded reads), excluding the later family directory.
pub(super) fn digest(fields: &[Value]) -> Result<[u8; 32], Error> {
    let Some(Value::Bytes(payload)) = fields.first() else {
        return Err(worth_relational::Error::Corrupt("question evidence").into());
    };
    Ok(worth_id::Derivation::new(worth_id::Domain::Effect)
        .fixed(b"worth.jobs.evidence\0")
        .framed(payload.as_bytes())
        .finish())
}

pub(crate) fn effect_fence(
    core: &Arc<crate::home::Core>,
    tx: &mut worth_relational::Tx,
    question: worth_relational::EffectQuestion,
    row: EntityId,
) -> Result<worth_relational::EffectFence, Error> {
    let now = core.now()?;
    let work = core.admission_work();
    let mut evidence = None;
    for view in tx.effect_views(&question, now)?.into_iter().flatten() {
        let reader = view.audience().into();
        let fenced = Fenced {
            posture: view.posture()?.into(),
            view,
        };
        let source = (core, core.rel.blobs().clone());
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
        if evidence.is_none() {
            let layout = core.lowered.layout(row.table())?;
            let view = pinned.origin();
            let subject = view.get(row, layout.aspect_of(0)?)?;
            let Some(Value::Entity(subject)) = subject.as_ref().and_then(|c| c.field(0)?.value())
            else {
                break;
            };
            let payload = view.get(row, answer_aspect(layout.name()))?;
            let Some(payload) = payload.as_ref().and_then(|c| c.field(0)?.value()) else {
                break;
            };
            evidence = Some(worth_relational::EffectEvidence {
                subject: *subject,
                digest: digest(std::slice::from_ref(payload))?,
                line: found.line,
                witnesses: found.witnesses,
                below: Vec::new(),
            });
        }
        let held = evidence.as_mut().ok_or(Error::release_unavailable())?;
        held.below.extend(pin.rests_on(&found.reads, &work)?);
    }
    work.require_running()?;
    Ok(tx.effect_fence(question, evidence, now)?)
}
