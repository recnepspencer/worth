//! Typed answer rows use the producer recorder and the ordinary answer-line
//! walk. Only this reader opens the payload aspect, under the row's witnesses.
use super::{
    evidence, Call, Confined, Demanded, Error, Inherited, MemoDisclosure, PinnedSnapshot, Reading,
};
use crate::{schema::answer_aspect, AnswerLine, StandingVerdict, Work};
use std::sync::Arc;
use worth_id::{BranchId, CommitId, EntityId};
use worth_query_decl::{
    decode_atomic, encode_atomic, Declares, Entity, EntityRef, NoRefusal, Producer, WorthAnswer,
    WorthEntity, WorthProducer,
};
use worth_relational::{MemoWitness, ReadView, RecordedReads};
use worth_value::{Timestamp, Value};

/// A producer's one implementation for an answer subject. All snapshot
/// inputs must come through the confined reader. A required producer uses
/// the already settled output on the subject.
// v2-guard: law-trait
pub trait AnswerQuestion<P>: WorthProducer {
    type Subject: WorthEntity;
    fn evaluate(
        reads: &Confined<'_, P>,
        subject: EntityRef<Self::Subject>,
    ) -> Result<Self::Output, Error>;
}

/// A value that passed the history and deadline checks on this pin.
pub struct CurrentAnswer<'v, A: WorthAnswer> {
    pub(crate) value: A::Value,
    pub(crate) line: Box<AnswerLine>,
    pin: std::marker::PhantomData<&'v A>,
}

impl<A: WorthAnswer> CurrentAnswer<'_, A> {
    pub fn value(&self) -> &A::Value {
        &self.value
    }

    /// Basis of the asking action, including for an equal-result re-ask.
    pub fn asked_on(&self) -> CommitId {
        CommitId::from_bytes(self.line.evidence_stamp())
    }
}

/// A broken line never supplies a current value.
pub struct RetiredAnswer<'v, A: WorthAnswer> {
    value: Option<A::Value>,
    pin: std::marker::PhantomData<&'v A>,
}

impl<A: WorthAnswer> RetiredAnswer<'_, A> {
    pub fn historical(&self) -> Option<&A::Value> {
        self.value.as_ref()
    }
}

/// The disclosed answer on one pinned branch revision.
pub enum Standing<'v, A: WorthAnswer> {
    Open,
    Current(CurrentAnswer<'v, A>),
    Retired(RetiredAnswer<'v, A>),
    Expired { at: Timestamp },
}

pub(crate) struct Observation {
    pub(crate) reads: Arc<RecordedReads>,
    pub(crate) deadlines: Arc<std::collections::BTreeSet<EntityId>>,
    pub(crate) witnesses: Arc<std::collections::BTreeSet<MemoWitness>>,
    value: Value,
}

impl Observation {
    pub(crate) fn encode(&self, line: &AnswerLine, view: &ReadView) -> Result<Value, Error> {
        let mut fields = vec![
            Value::UInt(view.branch().get()),
            Value::Entity(view.audience().principal()),
            encode_atomic(&line.evidence_stamp())?,
            encode_atomic(&line.deadline())?,
            self.value.clone(),
        ];
        fields.extend(self.reads.evidence(&self.witnesses)?);
        Ok(encode_atomic(&fields)?)
    }
}

/// Inspect a rehydrated line from where this reader's last finished walk
/// of it ended. A refused walk keeps nothing new.
fn inspect_onward(
    pinned: &super::Pinned,
    view: &ReadView,
    line: &mut AnswerLine,
    work: &Work,
) -> Result<StandingVerdict, Error> {
    let memo = &pinned.core.memo;
    let key = view.line_key(line)?;
    if let Some(prefix) = memo.lock()?.checked(&key) {
        line.resume(prefix);
    }
    let verdict = super::answer_line::inspect(pinned, view, line, work)?;
    if verdict != StandingVerdict::ForeignLine
        && let Some(prefix) = line.checked()
    {
        memo.lock()?.keep_checked(prefix);
    }
    Ok(verdict)
}

impl<P> PinnedSnapshot<P> {
    pub(crate) fn observe_question<A: WorthAnswer>(
        &self,
        subject: EntityRef<A::Subject>,
    ) -> Result<Observation, Error>
    where
        P: Declares<Entity, A::Subject> + Declares<Producer, A::Question>,
        A::Question: AnswerQuestion<P, Subject = A::Subject>,
    {
        let pinned = self.pinned()?;
        let disclosure = MemoDisclosure::capture(pinned)?;
        let decl = A::Question::PRODUCER;
        let key = subject.id().to_le_bytes();
        let reading = if decl.is_required() || decl.memo_footprint().is_some() {
            Reading::for_rows(&key, &[])
                .with_queries()
                .with_dynamic_reads()
        } else {
            Reading::whole_tables(&key)
        };
        // Never recall a root supplied by a caller's ad hoc memo closure.
        let work = pinned.core.review_work();
        let mut call = Call::new(
            &work,
            Inherited {
                answering: true,
                ..Inherited::default()
            },
            true,
        );
        call.enter(pinned, decl, &reading)?;
        let (_, output) = self.inner.compute(
            decl,
            &disclosure,
            reading,
            &mut |inner| {
                let confined = Confined::new(inner);
                let answer = if decl.is_required() {
                    confined
                        .produced::<A::Question, _>(subject)
                        .and_then(|output| output.ok_or(Error::NotFound(subject.id())))
                } else {
                    A::Question::evaluate(&confined, subject)
                };
                answer.map_err(Demanded::<NoRefusal>::from)
            },
            &mut call,
        )?;
        let mut evidence = call.evidence.into_inner();
        for view in std::mem::take(&mut evidence.views) {
            let rows = view.answer_rows().ok_or_else(|| {
                Error::unsupported(decl.name(), "the question requires row disclosure")
            })?;
            for (entity, scope, needed) in rows {
                evidence.witness(
                    pinned,
                    MemoWitness {
                        entity,
                        scope,
                        needed: needed.stored(),
                    },
                );
            }
        }
        if evidence.incomplete || !pinned.records() {
            return Err(Error::unsupported(
                decl.name(),
                "a complete recorded reading is required",
            ));
        }
        let rights = evidence::witnesses(
            evidence
                .witnesses
                .iter()
                .map(|w| (w.entity, w.scope, (w.needed.0, &w.needed.1[..]))),
        )
        .ok_or(Error::ReleaseUnavailable)?;
        if !disclosure.view.rely_on_witnesses(rights)? {
            return Err(Error::ReleaseUnavailable);
        }
        let value = A::supplied(output);
        Ok(Observation {
            reads: Arc::new(evidence.session.finish()),
            deadlines: evidence.deadline_rows,
            witnesses: evidence.witnesses,
            value: encode_atomic(&value)?,
        })
    }

    /// Read a declared answer. Unknown, undisclosed and foreign lines
    /// all yield `None`. No producer runs during inspection.
    pub fn standing<A: WorthAnswer>(
        &self,
        row: EntityRef<A>,
    ) -> Result<Option<Standing<'_, A>>, Error>
    where
        P: Declares<Entity, A> + Declares<Producer, A::Question>,
    {
        self.standing_with(row, &self.pinned()?.core.review_work())
    }

    /// As [Self::standing], charging traversal to the supplied compute job.
    pub fn standing_with<A: WorthAnswer>(
        &self,
        row: EntityRef<A>,
        work: &Work,
    ) -> Result<Option<Standing<'_, A>>, Error>
    where
        P: Declares<Entity, A> + Declares<Producer, A::Question>,
    {
        let pinned = self.pinned()?;
        let layout = pinned.core.lowered.layout(A::ENTITY.table())?;
        let corrupt = || worth_relational::Error::Corrupt("answer evidence");
        pinned.read(|view| {
            let cell = view.get(row.id(), answer_aspect(layout.name))?;
            let Some(payload) = cell.as_ref().and_then(|r| r.field(0)?.value()) else {
                return Ok(None);
            };
            let fields: Vec<Value> = decode_atomic(payload)?;
            let [Value::UInt(branch), Value::Entity(_asker), basis, until, value, tail @ ..] =
                fields.as_slice()
            else {
                return Err(corrupt().into());
            };
            let Some(metadata) = crate::memo::stored::metadata(&pinned.core.program, tail, None)?
            else {
                return Ok(None);
            };
            let witnesses = evidence::witnesses(
                metadata
                    .witnesses
                    .iter()
                    .map(|w| (w.entity, w.scope, (w.needed.0, &w.needed.1[..]))),
            )
            .ok_or_else(corrupt)?;
            if !view.rely_on_witnesses(witnesses)? {
                return Ok(None);
            }
            let mut line = view.resume_answer_line(
                (row.id(), layout.aspect_of(1)?),
                Arc::new(metadata.reads),
                (
                    BranchId::new(*branch),
                    CommitId::from_bytes(decode_atomic(basis)?),
                ),
                decode_atomic(until)?,
            );
            let pin = std::marker::PhantomData;
            Ok(match inspect_onward(pinned, view, &mut line, work)? {
                StandingVerdict::ForeignLine => None,
                StandingVerdict::Expired => Some(Standing::Expired {
                    at: line.deadline().ok_or_else(corrupt)?,
                }),
                StandingVerdict::Retired => Some(Standing::Retired(RetiredAnswer {
                    value: decode_atomic(value)?,
                    pin,
                })),
                StandingVerdict::Current => Some(match decode_atomic::<Option<A::Value>>(value)? {
                    Some(value) => Standing::Current(CurrentAnswer {
                        value,
                        line: Box::new(line),
                        pin,
                    }),
                    None => Standing::Open,
                }),
            })
        })
    }
}
