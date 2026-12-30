//! The asking transaction owns the only write to an answer and its basis.
use super::Draft;
use crate::home::Fenced;
use crate::schema::answer_aspect;
use crate::{Error, PinnedSnapshot, Standing};
use worth_query_decl::{encode_atomic, Declares, Entity, EntityRef, Producer, WorthAnswer, Writes};
use worth_value::Value;

/// Identity of a newly asked question. Holding this receipt grants no
/// standing on a later revision.
pub struct Asked<A: WorthAnswer> {
    row: EntityRef<A>,
}

impl<A: WorthAnswer> Asked<A> {
    pub fn row(&self) -> EntityRef<A> {
        self.row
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

    /// Evaluate the declared question against this attempt's parent.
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
        let witnesses: Vec<_> = observation
            .witnesses
            .iter()
            .map(|w| w.entity)
            .chain([subject.id()])
            .collect();
        let key = encode_atomic(&(
            view.commit().to_bytes(),
            (view.branch().get(), subject.id()),
        ))?;
        let Value::Bytes(bytes) = key else {
            return Err(Error::ReleaseUnavailable);
        };
        let tx = &mut self.inner.tx;
        let id = tx
            .field_writes()
            .insert_witnessed(layout.table, bytes.as_bytes(), &witnesses)?;
        let stamp = layout.aspect_of(1)?;
        let line = view.record_answer_line(
            (id, stamp),
            observation.reads.clone(),
            observation.deadlines.iter().copied(),
        )?;
        tx.require_answer_line(line.clone(), observation.below.clone());
        let payload = observation.encode(&line, view)?;
        let mut writes = tx.field_writes();
        writes.put(id, layout.aspect_of(0)?, vec![Value::Entity(subject.id())])?;
        writes.put(id, answer_aspect(layout.name), vec![payload])?;
        writes.put(id, stamp, vec![encode_atomic(&line.evidence_stamp())?])?;
        self.inner.log.wrote(layout.name);
        self.inner.log.fields.created.insert(id);
        Ok(Asked {
            row: EntityRef::new(id)?,
        })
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
        let below = pin.rests_on(&answer.reads)?;
        self.inner.tx.require_answer_line(*answer.line, below);
        Ok(answer.value)
    }
}
