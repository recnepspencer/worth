//! Bind a producer's recorded observations to the field named by publishes.
//! The field itself is written by the asking action. Inspecting its history
//! never runs a producer or substitutes a currently resident answer.
use super::{
    dependencies, record, Call, Confined, Demanded, Error, Inherited, MemoDisclosure,
    PinnedSnapshot, Reading,
};
use crate::read::JobContext;
use crate::{AnswerLine, StandingVerdict, Work};
use std::sync::Arc;
use worth_query_decl::{Declares, FieldType, Producer, WorthProducer};
use worth_relational::ReadsToCompare;

impl<P, S> JobContext<'_, P, S> {
    /// Compute or recall a complete reading on this commit. The next
    /// action must write [`AnswerLine::evidence_stamp`] to the dedicated
    /// `[u8; 32]` field named by [`Reading::publishes`].
    /// This records applicability, not permission to publish a value.
    pub fn record_answer_line<W: WorthProducer>(
        &self,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>, &Work) -> Result<W::Output, Demanded<W::Refusal>>,
    ) -> Result<(W::Output, AnswerLine), Demanded<W::Refusal>>
    where
        P: Declares<Producer, W>,
    {
        let pinned = self.head.pinned()?;
        super::persisted::reusable(W::PRODUCER)?;
        let (id, field) = reading.output.ok_or_else(|| {
            Error::unsupported(W::PRODUCER.name(), "a published evidence field is required")
        })?;
        let layout = pinned.core.lowered.layout(id.table())?;
        if pinned
            .core
            .program
            .entity(layout.name)
            .is_some_and(|entity| entity.answers().is_some())
        {
            return Err(Error::unsupported(
                layout.name,
                "only Draft::ask publishes answer evidence",
            )
            .into());
        }
        let aspect = layout.aspect_of(field)?;
        if !layout.fields.get(field).is_some_and(|decl| {
            decl.identity().identity_tag() == <[u8; 32]>::IDENTITY.identity_tag()
        }) {
            return Err(Error::unsupported(
                W::PRODUCER.name(),
                "answer evidence requires a dedicated [u8; 32] stamp field",
            )
            .into());
        }
        let mut call = Call::of::<W>(self.work(), Inherited::default());
        let value = self.head.produce_owned::<W>(
            reading,
            |inner| produce(&Confined::new(inner), inner.call.work),
            &mut call,
        )?;
        let evidence = call.evidence.into_inner();
        let Some(reads) = evidence.completed.filter(|_| !evidence.incomplete) else {
            return Err(Error::unsupported(
                W::PRODUCER.name(),
                "a complete recorded reading is required",
            )
            .into());
        };
        let line = pinned.read(|view| {
            Ok(view.record_answer_line(
                (id, aspect),
                reads.clone(),
                evidence.deadline_rows.iter().copied(),
            )?)
        })?;
        Ok((value, line))
    }
}

impl<P> PinnedSnapshot<P> {
    /// Inspect every relevant step on the evidence line under this pin's
    /// disclosure. A refused walk never installs a partial checked prefix.
    pub fn answer_standing(
        &self,
        line: &mut AnswerLine,
        work: &Work,
    ) -> Result<StandingVerdict, Error> {
        let pinned = self.pinned()?;
        pinned.read(|view| inspect(pinned, view, line, work))
    }
}

pub(super) fn inspect(
    pinned: &super::Pinned,
    view: &worth_relational::ReadView,
    line: &mut AnswerLine,
    work: &Work,
) -> Result<StandingVerdict, Error> {
    let posture = view.posture()?.into();
    pinned
        .core
        .rel
        .answer_standing(view, line, work, |reads, old, new| {
            let disclosure = MemoDisclosure {
                posture,
                view: Arc::new(new),
            };
            Ok(record::installed(pinned, reads)
                && dependencies::compare(pinned, &disclosure, reads, old, &ReadsToCompare::All)?)
        })
}
