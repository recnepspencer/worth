//! Typed answer rows use the producer recorder and the ordinary answer-line
//! walk. Only this reader opens the payload aspect, under the row's witnesses.
use super::{
    evidence, Call, Confined, Demanded, Error, Inherited, MemoDisclosure, PinnedSnapshot, Reading,
};
use crate::{schema::answer_aspect, AnswerLine, StandingVerdict, Work};
use std::sync::Arc;
use worth_authz::Rights;
use worth_id::{BranchId, CommitId, EntityId, ScopeKey};
use worth_query_decl::{
    decode_atomic, encode_atomic, Declares, Entity, EntityRef, FamilyAnswer, FamilyPart, NoRefusal,
    PartKey, Producer, WorthAnswer, WorthBinaryValue, WorthEntity, WorthProducer,
};
use worth_relational::{MemoWitness, ReadView, RecordedReads};
use worth_value::{
    decode_evolved, encode_column, BlobRef, DecodeBudget, InlineBytes, Timestamp, Value,
};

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
    /// What the question tells its answerer, with every blob it hands over.
    /// Empty for an answer its question computed.
    pub(crate) question: (InlineBytes, Vec<BlobRef>),
    value: Option<InlineBytes>,
}

impl Observation {
    pub(crate) fn encode(&self, line: &AnswerLine, view: &ReadView) -> Result<Vec<Value>, Error> {
        Asking {
            branch: view.branch(),
            asker: view.audience().principal(),
            basis: line.evidence_stamp(),
            until: line.deadline(),
            value: self.value.clone(),
            question: self.question.0.clone(),
            family: InlineBytes::from_array(&[]),
            evidence: self.reads.evidence(&self.witnesses)?,
        }
        .encode()
    }
}

/// The two stored fields of one asked row: what it holds, and the directory
/// of its family. Everything but the value and its family is fixed by the ask.
pub(crate) struct Asking {
    branch: BranchId,
    asker: EntityId,
    basis: [u8; 32],
    until: Option<Timestamp>,
    /// The value's column, once supplied.
    pub(crate) value: Option<InlineBytes>,
    /// The question's output column, for whoever answers it.
    pub(crate) question: InlineBytes,
    /// The directory of the parts that came with the value; empty without.
    pub(crate) family: InlineBytes,
    evidence: Vec<Value>,
}

impl Asking {
    pub(crate) fn encode(self) -> Result<Vec<Value>, Error> {
        let mut fields = vec![
            Value::UInt(self.branch.get()),
            Value::Entity(self.asker),
            encode_atomic(&self.basis)?,
            encode_atomic(&self.until)?,
            encode_atomic(&self.value)?,
            Value::Bytes(self.question),
        ];
        fields.extend(self.evidence);
        Ok(vec![encode_atomic(&fields)?, Value::Bytes(self.family)])
    }

    fn decode(payload: &Value, family: &Value) -> Result<Self, Error> {
        let mut fields: Vec<Value> = decode_atomic(payload)?;
        let evidence = fields.split_off(fields.len().min(6));
        let (
            [Value::UInt(branch), Value::Entity(asker), basis, until, value, Value::Bytes(question)],
            Value::Bytes(family),
        ) = (fields.as_slice(), family)
        else {
            return Err(corrupt());
        };
        Ok(Self {
            branch: BranchId::new(*branch),
            asker: *asker,
            basis: decode_atomic(basis)?,
            until: decode_atomic(until)?,
            value: decode_atomic(value)?,
            question: question.clone(),
            family: family.clone(),
            evidence,
        })
    }
}

fn corrupt() -> Error {
    worth_relational::Error::Corrupt("answer evidence").into()
}

/// One asked row as a reader covering every witness finds it.
pub(crate) struct Inspected {
    pub(crate) asking: Asking,
    pub(crate) line: AnswerLine,
    pub(crate) witnesses: Vec<(EntityId, ScopeKey, Rights)>,
    pub(crate) verdict: StandingVerdict,
}

impl Inspected {
    /// Whether the question still stands and waits for its value.
    pub(crate) fn is_open(&self) -> bool {
        self.verdict == StandingVerdict::Current && self.asking.value.is_none()
    }
}

/// Reads and walks asked row `row`. Unknown, undisclosed and foreign rows
/// all yield `None`.
pub(crate) fn inspect(
    pinned: &super::Pinned,
    view: &ReadView,
    row: EntityId,
    work: &Work,
) -> Result<Option<Inspected>, Error> {
    let layout = pinned.core.lowered.layout(row.table())?;
    let cell = view.get(row, answer_aspect(layout.name))?;
    let field = |at| cell.as_ref().and_then(|r| r.field(at)?.value());
    let (Some(payload), Some(family)) = (field(0), field(1)) else {
        return Ok(None);
    };
    let asking = Asking::decode(payload, family)?;
    let program = &pinned.core.program;
    let Some(metadata) = crate::memo::stored::metadata(program, &asking.evidence, None)? else {
        return Ok(None);
    };
    let witnesses = evidence::witnesses(
        (metadata.witnesses.iter()).map(|w| (w.entity, w.scope, (w.needed.0, &w.needed.1[..]))),
    )
    .ok_or_else(corrupt)?;
    if !view.rely_on_witnesses(witnesses.iter().cloned())? {
        return Ok(None);
    }
    let mut line = view.resume_answer_line(
        (row, layout.aspect_of(1)?),
        Arc::new(metadata.reads),
        (asking.branch, CommitId::from_bytes(asking.basis)),
        asking.until,
    );
    let verdict = inspect_onward(pinned, view, &mut line, work)?;
    Ok(
        (verdict != StandingVerdict::ForeignLine).then_some(Inspected {
            asking,
            line,
            witnesses,
            verdict,
        }),
    )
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
        let answering = Inherited {
            answering: true,
            ..Inherited::default()
        };
        let mut call = Call::new(&work, answering, true);
        call.enter(pinned, decl, &reading)?;
        let (_, output) = self.inner.compute(
            decl,
            &disclosure,
            reading,
            &mut |inner| {
                let confined = Confined::new(inner);
                let output = if decl.is_required() {
                    confined
                        .produced::<A::Question, _>(subject)?
                        .ok_or(Error::NotFound(subject.id()))
                } else {
                    A::Question::evaluate(&confined, subject)
                };
                output.map_err(Demanded::<NoRefusal>::from)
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
        let question = if A::ENTITY.awaits_answer() {
            let column = encode_column(&output)?;
            let blobs = column.blobs().to_vec();
            (InlineBytes::try_new(column.into_vec())?, blobs)
        } else {
            (InlineBytes::from_array(&[]), Vec::new())
        };
        let value = A::supplied(output).map(|value| column_of(&value));
        Ok(Observation {
            reads: Arc::new(evidence.session.finish()),
            deadlines: evidence.deadline_rows,
            witnesses: evidence.witnesses,
            question,
            value: value.transpose()?,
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
        pinned.read(|view| {
            let Some(found) = inspect(pinned, view, row.id(), work)? else {
                return Ok(None);
            };
            let value = (found.asking.value.as_ref())
                .map(|value| decode_evolved::<A::Value>(value.as_bytes(), DecodeBudget::STORED))
                .transpose()?;
            let pin = std::marker::PhantomData;
            Ok(match (found.verdict, value) {
                (StandingVerdict::ForeignLine, _) => None,
                (StandingVerdict::Expired, _) => Some(Standing::Expired {
                    at: found.line.deadline().ok_or_else(corrupt)?,
                }),
                (StandingVerdict::Retired, value) => {
                    Some(Standing::Retired(RetiredAnswer { value, pin }))
                }
                (StandingVerdict::Current, None) => Some(Standing::Open),
                (StandingVerdict::Current, Some(value)) => Some(Standing::Current(CurrentAnswer {
                    value,
                    line: Box::new(found.line),
                    pin,
                })),
            })
        })
    }

    /// Whether the answer owning a family stands, and the directory its
    /// value came with. `None` for a row this reader may not see whole, or
    /// one still waiting for its value.
    #[doc(hidden)]
    pub fn answer_family<A: FamilyAnswer>(
        &self,
        row: EntityRef<A>,
    ) -> Result<Option<(bool, InlineBytes)>, Error>
    where
        P: Declares<Entity, A>,
    {
        let pinned = self.pinned()?;
        pinned.read(|view| {
            let found = inspect(pinned, view, row.id(), &pinned.core.review_work())?;
            Ok(found
                .filter(|found| found.asking.value.is_some())
                .map(|found| {
                    let current = found.verdict == StandingVerdict::Current;
                    (current, found.asking.family)
                }))
        })
    }

    /// The row of the part of `owner` at `key`, whether or not it exists.
    pub fn part_ref<C: FamilyPart>(
        &self,
        owner: EntityRef<C::Owner>,
        key: C::Key,
    ) -> Result<EntityRef<C>, Error>
    where
        P: Declares<Entity, C>,
    {
        let key = key.coordinate().to_le_bytes();
        let id = worth_relational::part_row(C::ENTITY.table(), owner.id(), &key);
        Ok(EntityRef::new(id)?)
    }
}

pub(crate) fn column_of<T: WorthBinaryValue>(value: &T) -> Result<InlineBytes, Error> {
    Ok(InlineBytes::try_new(encode_column(value)?.into_vec())?)
}
