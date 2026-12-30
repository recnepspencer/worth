//! Typed answer rows keep what their question read, and the digest of every
//! answer it was given. Standing is decided by the ordinary answer-line
//! walk. Only this reader opens the payload aspect, under the row's
//! witnesses.
use super::{asking, disclosure, engine, PinnedSnapshot};
use crate::{schema::answer_aspect, Error, StandingVerdict, Work};
use std::sync::Arc;
use worth_authz::Rights;
use worth_id::{BranchId, CommitId, EntityId, ScopeKey};
use worth_query_decl::{
    decode_atomic, encode_atomic, Answer, Declares, Entity, EntityRef, FamilyAnswer, FamilyPart,
    PartKey, Producer, WorthAnswer, WorthBinaryValue, WorthProducer,
};
use worth_relational::{AnswerLine, MemoWitness, ReadView, RecordedReads};
use worth_value::{
    decode_evolved, encode_column, BlobRef, DecodeBudget, InlineBytes, Timestamp, Value,
};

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
    pub(crate) deadlines: Arc<std::collections::BTreeSet<worth_relational::MemoDeadline>>,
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
    pub(crate) reads: Arc<RecordedReads>,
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
    let witnesses = disclosure::witnesses(&metadata.witnesses).ok_or_else(corrupt)?;
    if !view.rely_on_witnesses(witnesses.iter().cloned())? {
        return Ok(None);
    }
    let reads = Arc::new(metadata.reads);
    let mut line = view.resume_answer_line(
        (row, layout.aspect_of(1)?),
        reads.clone(),
        (asking.branch, CommitId::from_bytes(asking.basis)),
        asking.until,
    );
    let verdict = inspect_onward(pinned, view, &mut line, work)?;
    Ok(
        (verdict != StandingVerdict::ForeignLine).then_some(Inspected {
            asking,
            reads,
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
    if !view.epoch_certified() {
        return super::answer_line::inspect(pinned, view, line, work);
    }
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
        let output = match asking::decoded::<A::Question>(&cached.value)? {
            Answer::Answered(output) => output,
            Answer::Declined(_) => return Err(Error::QuestionDeclined { recipe }),
        };
        let question = if A::ENTITY.awaits_answer() {
            let column = encode_column(&output)?;
            let blobs = column.blobs().to_vec();
            (InlineBytes::try_new(column.into_vec())?, blobs)
        } else {
            (InlineBytes::from_array(&[]), Vec::new())
        };
        let value = A::supplied(output).map(|value| column_of(&value));
        Ok(Observation {
            reads: cached.reads.clone(),
            below,
            deadlines: cached.deadline_sources.clone(),
            witnesses: cached.witnesses.clone(),
            question,
            value: value.transpose()?,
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
                    reads: found.reads,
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

impl crate::home::Core {
    /// A packed part has exactly one entity field (the owner) and one
    /// blob field (the payload). The derive permits only scalar metadata.
    pub(crate) fn install_families(self: &Arc<Self>) -> Result<(), Error> {
        let mut parts = std::collections::BTreeMap::new();
        for part in self.program.parts().entities {
            let Some(owner) = part.part_of() else {
                continue;
            };
            let layout = self.lowered.layout(part.table())?;
            let via = layout
                .fields
                .iter()
                .position(|f| f.shape().target() == Some(owner))
                .ok_or_else(corrupt)?;
            let payload = layout
                .fields
                .iter()
                .position(|f| f.shape().kind() == worth_value::ValueKind::Blob)
                .ok_or_else(corrupt)?;
            parts.insert(
                part.table(),
                (layout.aspect_of(via)?, layout.aspect_of(payload)?),
            );
        }
        if parts.is_empty() {
            return Ok(());
        }
        let home = Arc::downgrade(self);
        self.rel
            .install_families(worth_relational::FamilyCustody::new(
                parts,
                move |view, row, work| {
                    let core = home.upgrade().ok_or(worth_relational::Error::HomeClosed)?;
                    let reader = view.audience().into();
                    let fenced = crate::home::Fenced {
                        posture: view.posture()?.into(),
                        view,
                    };
                    let pin = super::Pinned::in_attempt(core, fenced, reader);
                    let found = inspect(&pin, pin.origin(), row, work).map_err(|error| {
                        if let Error::Relational(e) = error {
                            return *e;
                        }
                        if let Error::Store(e) = error {
                            return worth_relational::Error::Store(*e);
                        }
                        if let Error::Exec(e) = error {
                            return e.into();
                        }
                        work.first_stop()
                            .map_or(worth_relational::Error::ReleaseUnavailable, Into::into)
                    })?;
                    Ok(found.map(|answer| worth_relational::FamilyOwner {
                        standing: answer.verdict,
                        supplied: answer.asking.value.is_some(),
                        directory_empty: answer.asking.family.as_bytes().is_empty(),
                    }))
                },
            ))?;
        Ok(())
    }
}
