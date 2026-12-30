//! Typed answer rows keep what their question read, and the digest of every
//! answer it was given. Standing is decided by the ordinary answer-line
//! walk. Only this reader opens the payload aspect, under the row's
//! witnesses.
use super::{asking, disclosure, engine, PinnedSnapshot};
use crate::{schema::answer_aspect, AnswerLine, Error, StandingVerdict, Work};
use std::sync::Arc;
use worth_id::{BranchId, CommitId, EntityId};
use worth_query_decl::{
    decode_atomic, encode_atomic, Answer, Declares, Entity, EntityRef, Producer, WorthAnswer,
    WorthProducer,
};
use worth_relational::{MemoWitness, ReadView, RecordedReads};
use worth_value::{Timestamp, Value};

/// A value that passed the history and deadline checks on this pin.
pub struct CurrentAnswer<'v, A: WorthAnswer> {
    pub(crate) value: A::Value,
    pub(crate) line: Box<AnswerLine>,
    pub(crate) reads: Arc<RecordedReads>,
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
    /// What the answers it was given read, all the way down.
    pub(crate) below: Vec<Arc<RecordedReads>>,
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
    pinned: &Arc<super::Pinned>,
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
    /// Runs the declared question and everything it asks, on this pin alone.
    /// A kept answer never stands in for an observation the branch records.
    pub(crate) fn observe_question<A: WorthAnswer>(
        &self,
        subject: EntityRef<A::Subject>,
    ) -> Result<Observation, Error>
    where
        P: Declares<Entity, A::Subject> + Declares<Producer, A::Question>,
    {
        let pinned = &self.inner.pinned;
        let recipe = A::Question::PRODUCER.name();
        let question = asking::encoded::<A::Question>(&subject)?;
        let work = pinned.core.review_work();
        let (settled, below) = engine::observed(pinned, &work, &question)?;
        if !settled.covered {
            return Err(Error::unsupported(
                recipe,
                "a complete recorded reading is required",
            ));
        }
        let cached = settled.cached;
        let value = match asking::decoded::<A::Question>(&cached.value)? {
            Answer::Answered(output) => A::supplied(output),
            Answer::Declined(_) => return Err(Error::QuestionDeclined { recipe }),
        };
        Ok(Observation {
            reads: cached.reads.clone(),
            below,
            deadlines: cached.deadline_rows.clone(),
            witnesses: cached.witnesses.clone(),
            value: encode_atomic(&value)?,
        })
    }

    /// Read a declared answer. Unknown, undisclosed and foreign lines
    /// all yield `None`. The question itself never runs again. An answer it
    /// was given is settled again where the branch may have moved it.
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
        self.pinned()?;
        let pinned = &self.inner.pinned;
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
            let witnesses = disclosure::witnesses(&metadata.witnesses).ok_or_else(corrupt)?;
            if !view.rely_on_witnesses(witnesses)? {
                return Ok(None);
            }
            let reads = Arc::new(metadata.reads);
            let mut line = view.resume_answer_line(
                (row.id(), layout.aspect_of(1)?),
                reads.clone(),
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
                        reads,
                        pin,
                    }),
                    None => Standing::Open,
                }),
            })
        })
    }
}
