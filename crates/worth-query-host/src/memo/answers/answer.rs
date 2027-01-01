//! Typed answer rows keep what their question read, and the digest of every
//! answer it was given. Standing is decided by the ordinary answer-line
//! walk. Only this reader opens the payload aspect, under the row's
//! witnesses.
use super::{asking, disclosure, engine, ReadHead};
use crate::{Error, Work};
use std::sync::Arc;
use worth_authz::Rights;
use worth_id::{CommitId, EntityId, ScopeKey};
use worth_query_decl::lowering::{Declares, Entity, FamilyAnswer, Producer, WorthAnswer};
use worth_query_decl::{EntityRef, Reply, WorthBinaryValue};
use worth_query_settle::answer_aspect;
use worth_relational::StandingVerdict;
use worth_relational::{AnswerLine, MemoWitness, ReadView, RecordedReads};
use worth_value::{
    decode_evolved, encode_column, BlobRef, DecodeBudget, RawBytes, Timestamp, Value,
};

/// The disclosed answer on one pinned branch revision.
pub enum Standing<A: WorthAnswer> {
    Open,
    Current { value: A::Value, asked_on: CommitId },
    Retired { historical: Option<A::Value> },
    Expired { at: Timestamp },
}

pub(crate) struct CurrentStanding<A: WorthAnswer> {
    pub(crate) value: A::Value,
    pub(crate) line: Box<AnswerLine>,
    pub(crate) reads: Arc<RecordedReads>,
}

pub(crate) struct Observation {
    pub(crate) reads: Arc<RecordedReads>,
    /// What the answers it was given read, all the way down.
    pub(crate) below: Vec<Arc<RecordedReads>>,
    pub(crate) deadlines: Arc<std::collections::BTreeSet<worth_relational::MemoDeadline>>,
    pub(crate) witnesses: Arc<std::collections::BTreeSet<MemoWitness>>,
    /// What the question tells its answerer, with every blob it hands over.
    /// Empty for an answer its question computed.
    pub(crate) question: (RawBytes, Vec<BlobRef>),
    value: Option<RawBytes>,
}

impl Observation {
    pub(crate) fn encode(&self, line: &AnswerLine, view: &ReadView) -> Result<Vec<Value>, Error> {
        worth_query_runtime::asking_new(
            (
                view.branch(),
                view.audience().principal(),
                line.evidence_stamp(),
            ),
            (line.deadline(), self.value.clone()),
            (self.question.0.clone(), RawBytes::from_array(&[])),
            self.reads.evidence(&self.witnesses)?,
        )
        .encode()
    }
}

use worth_query_runtime::Asking;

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
        self.verdict == StandingVerdict::Current
            && worth_query_runtime::asking_value(&self.asking).is_none()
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
    let Some(opened) = disclosed_answer(pinned, view, row)? else {
        return Ok(None);
    };
    let Opened {
        asking,
        reads,
        mut line,
        witnesses,
    } = opened;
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

struct Opened {
    asking: Asking,
    reads: Arc<RecordedReads>,
    line: AnswerLine,
    witnesses: Vec<(EntityId, ScopeKey, Rights)>,
}

fn disclosed_answer(
    pinned: &super::Pinned,
    view: &ReadView,
    row: EntityId,
) -> Result<Option<Opened>, Error> {
    let layout = pinned.core.lowered.layout(row.table())?;
    let cell = view.get(row, answer_aspect(layout.name()))?;
    let field = |at| cell.as_ref().and_then(|r| r.field(at)?.value());
    let (Some(payload), Some(family)) = (field(0), field(1)) else {
        return Ok(None);
    };
    let asking = Asking::decode(payload, family)?;
    let program = &pinned.core.program;
    let Some(metadata) = worth_query_runtime::stored_metadata(
        program,
        worth_query_runtime::asking_evidence(&asking),
        None,
    )?
    else {
        return Ok(None);
    };
    let witnesses = disclosure::witnesses(&metadata.witnesses).ok_or_else(corrupt)?;
    if !view.rely_on_witnesses(witnesses.iter().cloned())? {
        return Ok(None);
    }
    let reads = Arc::new(metadata.reads);
    let line = view.resume_answer_line(
        (row, layout.aspect_of(1)?),
        reads.clone(),
        (
            worth_query_runtime::asking_branch(&asking),
            CommitId::from_bytes(worth_query_runtime::asking_basis(&asking)),
        ),
        worth_query_runtime::asking_until(&asking),
    );
    Ok(Some(Opened {
        asking,
        reads,
        line,
        witnesses,
    }))
}

/// Resolve the unique disclosed ask before walking its checked prefix.
fn latest(
    pin: &super::Pinned,
    view: &ReadView,
    subject: EntityId,
    table: worth_id::TableId,
) -> Result<Option<(EntityId, Opened)>, Error> {
    view.latest_answer(subject, table, |row| {
        let opened = disclosed_answer(pin, view, row)?;
        Ok(opened.map(|value| (CommitId::from_bytes(value.line.evidence_stamp()), value)))
    })
}

/// Only a current line depends on its historical child answers. A retired
/// line can have a different child digest, and cannot regain standing.
pub(super) fn standing_reads(
    pin: &super::Pinned,
    view: &ReadView,
    subject: EntityId,
    table: worth_id::TableId,
    work: &Work,
) -> Result<Option<Arc<RecordedReads>>, Error> {
    let Some((_, mut winner)) = latest(pin, view, subject, table)? else {
        return Ok(None);
    };
    let verdict = inspect_onward(pin, view, &mut winner.line, work)?;
    Ok((verdict == StandingVerdict::Current).then_some(winner.reads))
}

/// Equal postings alone cannot prove standing across intervening commits.
pub(super) fn same_standing(
    pin: &super::Pinned,
    old: &ReadView,
    new: &ReadView,
    subject: EntityId,
    table: worth_id::TableId,
) -> Result<bool, Error> {
    let work = pin.core.review_work();
    let standing = |view: &ReadView| -> Result<_, Error> {
        let Some((row, mut winner)) = latest(pin, view, subject, table)? else {
            return Ok(None);
        };
        let verdict = inspect_onward(pin, view, &mut winner.line, &work)?;
        Ok(Some((row, verdict)))
    };
    Ok(standing(old)? == standing(new)?)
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

mod standing;
pub use standing::StandingAnswer;

pub(crate) fn column_of<T: WorthBinaryValue>(value: &T) -> Result<RawBytes, Error> {
    Ok(RawBytes::try_new(encode_column(value)?.into_vec())?)
}

pub(crate) fn install_families(core: &Arc<crate::home::Core>) -> Result<(), Error> {
    let mut parts = std::collections::BTreeMap::new();
    for part in core.program.parts().entities {
        let Some(owner) = part.part_of() else {
            continue;
        };
        let layout = core.lowered.layout(part.table())?;
        let via = layout
            .fields()
            .iter()
            .position(|f| f.shape().target() == Some(owner))
            .ok_or_else(corrupt)?;
        let payload = layout
            .fields()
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
    let home = Arc::downgrade(core);
    core.rel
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
                    let inner = worth_query_runtime::error_into_inner(error);
                    if let worth_query_runtime::ErrorInner::Relational(e) = inner {
                        return *e;
                    }
                    if let worth_query_runtime::ErrorInner::Store(e) = inner {
                        return worth_relational::Error::Store(*e);
                    }
                    if let worth_query_runtime::ErrorInner::Exec(e) = inner {
                        return e.into();
                    }
                    work.first_stop()
                        .map_or(worth_relational::Error::ReleaseUnavailable, Into::into)
                })?;
                Ok(found.map(|answer| worth_relational::FamilyOwner {
                    standing: answer.verdict,
                    supplied: worth_query_runtime::asking_value(&answer.asking).is_some(),
                    directory_empty: worth_query_runtime::asking_family(&answer.asking)
                        .as_bytes()
                        .is_empty(),
                }))
            },
        ))?;
    Ok(())
}
