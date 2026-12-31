//! Settles one request's questions on one pin.
//!
//! A kept answer is checked in the order it was computed: its own reads
//! first, then each answer it was given, settled here and compared by
//! digest. The first difference runs its recipe again, so nothing the recipe
//! would no longer ask is ever settled. Checking holds its place on an
//! explicit stack, however deep the questions go. Only a recipe that runs
//! recurses, and it moves to a fresh stack before its thread's runs out.
//!
//! What settles is shared within the request at once and with the home only
//! after everything the request rests on was released.
mod publish;
mod recall;
mod run;
mod validate;

use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use worth_exec::{Due, Dues, Work};
use worth_query_decl::{NoRefusal, ProducerDecl};
use worth_relational::{ReadingKey, RecordedRead, RecordedReads};
use worth_value::Value;

use super::persisted::{binding, Slot};
use super::MemoDisclosure;
use crate::error::Demanded;
use crate::home::{ends_request, passing, Call, Pinned, Question, Recipe};
use crate::memo::stored::Demand;
use crate::memo::{Cached, Leader, MemoStore, Recording};
use crate::Error;
pub(super) use publish::Left;
use publish::{Children, Stage};
use recall::Begun;
pub(super) use run::Kind;
use validate::Verify;

pub(super) type Identity = [u8; 32];
/// Why a question has no answer, once a recipe's own refusal became one.
pub(super) type Ended = Demanded<NoRefusal>;
/// Computes one answer on the snapshot it is handed.
pub(super) type Body<'b> = dyn FnMut(&Call<'_>, &Arc<Pinned>) -> Result<Value, Ended> + 'b;

/// What one request may do with the answers of others.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Mode {
    /// Recall what stands and keep what is computed.
    Ask,
    /// As `Ask`, and save the answer with every answer it was given.
    Persist,
    /// Run every recipe and share nothing. An `answering` run also records
    /// the row rights an answer written to the branch depends on.
    Private { answering: bool },
}

/// The one request being answered.
pub(super) struct Engine<'a> {
    pinned: &'a Arc<Pinned>,
    pub(super) disclosure: MemoDisclosure,
    mode: Mode,
    /// Names the flights that only this request may join.
    number: u64,
    book: Mutex<Book>,
    ran: AtomicBool,
}

/// What this request settled, shared by the workers settling it.
#[derive(Default)]
struct Book {
    done: BTreeMap<Identity, Settled>,
    staged: BTreeMap<u64, Stage>,
    /// Up to here, what is staged is no longer to be kept.
    unkept: u64,
}

/// One answer that may be handed on within this request.
#[derive(Clone)]
pub(super) struct Settled {
    pub(super) cached: Arc<Cached>,
    pub(super) digest: Identity,
    /// Whether other requests may be answered with it too.
    pub(super) covered: bool,
    /// Its number once some of its work was charged to this request.
    publication: Option<u64>,
    /// Whether its own recipe ran.
    ran: bool,
    /// Cost of a completed leaf, if an earlier sibling must pay for it.
    cost: Option<worth_exec::CostRecord>,
    /// Whether the home had no room to keep it.
    passing: bool,
}

/// Where in the request a question is asked.
pub(super) struct Descent<'d> {
    pub(super) work: &'d Work,
    dues: Dues,
    /// Recipes that may still run inside one another on this stack.
    room: u32,
    /// Recipes already running around this question.
    depth: u64,
}

/// Recipes a stack of unknown size may hold.
const SHALLOW: u32 = 6;

impl<'d> Descent<'d> {
    fn top(work: &'d Work) -> Self {
        Self {
            work,
            dues: Dues::default(),
            room: SHALLOW,
            depth: 0,
        }
    }
}

/// One question with everything it is looked up by.
pub(super) struct Request {
    question: Question,
    pub(super) decl: ProducerDecl,
    key: ReadingKey,
    slot: Slot,
    recipe: Recipe,
    /// Whether it is what the request itself was asked.
    own: bool,
}

impl Request {
    pub(super) fn identity(&self) -> Identity {
        self.slot.demand.identity
    }
}

/// One question being settled, from its first lookup to its answer.
struct Frame<'f> {
    request: Request,
    check: Option<Verify>,
    lead: Option<Leader<'f>>,
    due: Option<Due>,
    /// What its running recipe charged for the reads it recorded.
    recording: Recording,
    /// Whether an answer it was given was charged to this request.
    dirty: bool,
    /// Whether it answers this caller alone: what is kept answers everyone
    /// else again once they can read what it rests on.
    local: bool,
}

impl Frame<'_> {
    fn new(request: Request) -> Self {
        Self {
            request,
            check: None,
            lead: None,
            due: None,
            recording: Recording::default(),
            dirty: false,
            local: false,
        }
    }
}

enum Step {
    /// Settle this question, then come back with its answer.
    Child(Question),
    Done(Settled),
}

/// Whether nothing else in the request can be answered either.
fn aborts(ended: &Ended) -> bool {
    matches!(ended, Demanded::Host(Error::ReleaseUnavailable))
        || ended.stop().is_some_and(ends_request)
}

/// Answers `question` by its installed recipe, for whoever holds `pinned`.
/// Hands over nothing that was not released.
pub(super) fn answer(
    pinned: &Arc<Pinned>,
    work: &Work,
    question: &Question,
    mode: Mode,
) -> Result<Settled, Ended> {
    settled(pinned, work, mode, |engine, at, left| {
        let mut request = engine.request(question)?;
        request.own = true;
        let (settled, lead) = engine.settle(at, request, None, left)?;
        let shared = settled.covered && engine.shares();
        let root = lead.filter(|_| shared);
        let root = root.map(|lead| (lead, settled.cached.clone()));
        Ok((settled, root))
    })
}

/// Releases and publishes what `run` settles under one request. A reader's
/// posture that moved before anything ran is met afresh, once.
pub(super) fn settled<'a, T>(
    pinned: &'a Arc<Pinned>,
    work: &Work,
    mode: Mode,
    run: impl FnMut(
        &Engine<'a>,
        &Descent<'_>,
        &mut Left,
    ) -> Result<(T, Option<(Leader<'a>, Arc<Cached>)>), Ended>,
) -> Result<T, Ended> {
    pinned.check_read()?;
    settle_disclosed(pinned, work, mode, run)
}

fn settle_disclosed<'a, T>(
    pinned: &'a Arc<Pinned>,
    work: &Work,
    mode: Mode,
    mut run: impl FnMut(
        &Engine<'a>,
        &Descent<'_>,
        &mut Left,
    ) -> Result<(T, Option<(Leader<'a>, Arc<Cached>)>), Ended>,
) -> Result<T, Ended> {
    if !pinned.is_attempt() {
        (pinned.core.rel)
            .track_readings(pinned.branch())
            .map_err(Error::from)?;
    }
    let ran = Cell::new(false);
    let mut attempt = || {
        let engine = Engine::new(pinned, mode)?;
        let mut left = Left::default();
        let settled = run(&engine, &Descent::top(work), &mut left);
        ran.set(engine.ran.load(Ordering::Acquire));
        match settled {
            Ok((answer, lead)) => {
                engine.publish(work, left, lead)?;
                Ok(Ok(answer))
            }
            // A refusal tells of the rows that led to it.
            Err(ended) => left.release(pinned).map(|()| Err(ended)),
        }
    };
    match attempt() {
        Err(Error::ReleaseUnavailable) | Ok(Err(Demanded::Host(Error::ReleaseUnavailable)))
            if !ran.get() =>
        {
            attempt()?
        }
        answer => answer?,
    }
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<'a> Engine<'a> {
    fn new(pinned: &'a Arc<Pinned>, mode: Mode) -> Result<Self, Error> {
        let number = pinned.core.memo.lock()?.touch();
        Ok(Self {
            pinned,
            disclosure: MemoDisclosure::capture(pinned)?,
            mode,
            number,
            book: Mutex::default(),
            ran: AtomicBool::new(false),
        })
    }

    fn memo(&self) -> &'a Mutex<MemoStore> {
        &self.pinned.core.memo
    }

    /// A historical step only needs evidence under the fixed head of this
    /// walk. No answer from the step can be published or shared with a
    /// different head. Its observations still pass the release fence.
    fn inspecting_history(&self) -> bool {
        self.mode == (Mode::Private { answering: false })
    }

    /// Whether other requests of this home may be handed its answers.
    fn shares(&self) -> bool {
        !matches!(self.mode, Mode::Private { .. }) && !self.pinned.is_attempt()
    }

    /// Whether what the reader may see changed since this request began.
    fn moved(&self) -> Result<bool, Error> {
        Ok(!self.disclosure.holds(self.pinned)?)
    }

    fn persists(&self) -> bool {
        self.mode == Mode::Persist
    }

    /// Whether a kept answer may stand in for running `decl`.
    fn recalls(&self, decl: ProducerDecl) -> bool {
        !matches!(self.mode, Mode::Private { .. }) && !decl.requires_fresh_occurrence()
    }

    pub(super) fn request(&self, question: &Question) -> Result<Request, Error> {
        let core = &self.pinned.core;
        let recipe = core.installed.recipes.get(&question.0)?.clone();
        let identity = question.0.question_key(&question.1);
        let posture = self.disclosure.posture;
        let demand = Demand {
            identity,
            binding: binding(&core.program, &identity, posture),
            producer: recipe.decl.name(),
            output: recipe.output(question.1.as_bytes())?,
        };
        let mut slot = Slot::of(demand, self.disclosure.clone());
        if self.persists() {
            slot.prepare_adoption(self.pinned);
        }
        Ok(Request {
            question: question.clone(),
            decl: recipe.decl,
            key: self.disclosure.key(identity),
            slot,
            recipe,
            own: false,
        })
    }

    /// Settles `root` and whatever checking it needs settled first. Its lead
    /// stays with the caller, to land once the answer was published.
    pub(super) fn settle(
        &self,
        at: &Descent<'_>,
        root: Request,
        mut body: Option<&mut Body<'_>>,
        left: &mut Left,
    ) -> Result<(Settled, Option<Leader<'a>>), Ended> {
        let mut stack = Vec::new();
        let mut frame = Frame::new(root);
        let mut returned = None;
        loop {
            let own = match &mut body {
                Some(body) if stack.is_empty() => Some(&mut **body),
                _ => None,
            };
            returned = match self.advance(at, &mut frame, returned, own, left) {
                Ok(Step::Child(question)) => {
                    // A cycle is met here as a flight that waits for itself.
                    let child = self.request(&question);
                    match child {
                        Ok(child) => {
                            stack.push(std::mem::replace(&mut frame, Frame::new(child)));
                            None
                        }
                        Err(error) => Some(Err(error.into())),
                    }
                }
                Ok(Step::Done(settled)) => {
                    let private = matches!(self.mode, Mode::Private { .. });
                    let fresh = frame.request.decl.requires_fresh_occurrence();
                    // One found on disk is found there again. Holding every
                    // one would hold more than the home may keep.
                    let elsewhere = settled.passing && settled.recalled();
                    if private || !(fresh || elsewhere) {
                        let done = &mut lock(&self.book).done;
                        done.insert(frame.request.identity(), settled.clone());
                    }
                    let Some(parent) = stack.pop() else {
                        return Ok((settled, frame.lead));
                    };
                    self.deliver(frame.lead.take(), &settled);
                    frame = parent;
                    Some(Ok(settled))
                }
                Err(ended) => {
                    let parent = stack.pop().filter(|_| !aborts(&ended));
                    let Some(parent) = parent else {
                        return Err(ended);
                    };
                    frame = parent;
                    Some(Err(ended))
                }
            };
        }
    }

    /// Hands a settled answer to the requests waiting for it. One that is
    /// not theirs to share leaves them to find their own.
    fn deliver(&self, lead: Option<Leader<'_>>, settled: &Settled) {
        if let Some(lead) = lead
            && settled.covered
            && self.shares()
        {
            lead.deliver(settled.cached.clone());
        }
    }

    fn advance(
        &self,
        at: &Descent<'_>,
        frame: &mut Frame<'a>,
        returned: Option<Result<Settled, Ended>>,
        body: Option<&mut Body<'_>>,
        left: &mut Left,
    ) -> Result<Step, Ended> {
        at.work.require_running()?;
        if frame.check.is_none() {
            match self.begin(at, frame, left)? {
                Begun::Done(settled) => return Ok(Step::Done(settled)),
                Begun::Check(check) => frame.check = Some(check),
                Begun::Run => return self.run(at, frame, body, left).map(Step::Done),
            }
        }
        if let Some(step) = self.validate(at, frame, returned, left)? {
            return Ok(step);
        }
        match self.replacement(at, frame, left)? {
            Begun::Done(settled) => return Ok(Step::Done(settled)),
            Begun::Check(check) => {
                frame.check = Some(check);
                if let Some(step) = self.validate(at, frame, None, left)? {
                    return Ok(step);
                }
            }
            Begun::Run => {}
        }
        self.run(at, frame, body, left).map(Step::Done)
    }
}

impl Engine<'_> {
    /// What every answer settled so far read itself, but `root`'s. For a
    /// request that ran each of them, this is all that its own answers rest
    /// on.
    fn rests_on(&self, root: Option<Identity>) -> Vec<Arc<RecordedReads>> {
        let book = lock(&self.book);
        (book.done.iter())
            .filter(|(id, _)| Some(**id) != root)
            .map(|(_, settled)| settled.cached.reads.clone())
            .collect()
    }
}

/// Runs `question` and all it asks, for an answer written to the branch,
/// with what the answers it was given read.
pub(super) fn observed(
    pinned: &Arc<Pinned>,
    work: &Work,
    question: &Question,
) -> Result<(Settled, Vec<Arc<RecordedReads>>), Ended> {
    let mode = Mode::Private { answering: true };
    settled(pinned, work, mode, |engine, at, left| {
        let request = engine.request(question)?;
        let root = request.identity();
        let (settled, _) = engine.settle(at, request, None, left)?;
        Ok(((settled, engine.rests_on(Some(root))), None))
    })
}

/// Settles again each answer `reads` was given, in the order it asked. `None`
/// from the first one that differs or has none here. A question that could
/// not be settled at all says nothing of the answer.
pub(super) fn given(
    pinned: &Arc<Pinned>,
    work: &Work,
    reads: &RecordedReads,
    mode: Mode,
) -> Result<Option<Given>, Error> {
    // The caller has already entered through the reader's fence. An
    // answer walk can be nested inside a confined case and hand us a
    // private historical view. It belongs to that walk, never to a
    // captured snapshot. Each recipe still gets its own confinement.
    let settled = settle_disclosed(pinned, work, mode, |engine, at, left| {
        let mut answers = Children::default();
        for read in reads.reads() {
            let RecordedRead::Asked {
                recipe,
                question,
                answer_digest,
            } = read
            else {
                continue;
            };
            let request = match engine.request(&(*recipe, question.clone())) {
                Ok(request) => request,
                Err(Error::Undeclared { .. }) => return Ok((None, None)),
                Err(error) => return Err(error.into()),
            };
            let (settled, lead) = match engine.settle(at, request, None, left) {
                Ok(settled) => settled,
                Err(Demanded::Host(error)) if !passing(&error) && !engine.moved()? => {
                    return Ok((None, None));
                }
                Err(ended) => return Err(ended),
            };
            engine.deliver(lead, &settled);
            if !settled.covered {
                // Nothing would tell when it stops holding.
                return Err(Error::ObservationUnavailable.into());
            }
            if settled.digest != *answer_digest {
                return Ok((None, None));
            }
            answers.settled(&settled);
        }
        let reads = engine.rests_on(None);
        Ok((Some(Given { answers, reads }), None))
    })?;
    Ok(settled)
}

/// Answers found to be the recorded ones.
pub(super) struct Given {
    pub(super) answers: Children,
    /// See [`Engine::rests_on`].
    pub(super) reads: Vec<Arc<RecordedReads>>,
}
