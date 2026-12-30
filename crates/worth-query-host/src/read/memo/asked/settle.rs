//! One depth-first machine for committed, cold, forked and preview pins.
//! Validation and execution both suspend on the same stack. No entry
//! becomes visible until the root has passed the release fence.
mod validate;

use super::super::{
    persisted::{self, Saves, Slot},
    stats, Evidence, MemoDisclosure, PinnedCore, Reading,
};
use super::{charge, decode, encode, Error, Question, Reply, Work, WorthRecipe};
use crate::kernel::{child_cutoff, retain_answer, Cut, Retention};
use crate::memo::{
    stored::{self, Demand, MemoBinding},
    Cached, Demands, Reservation,
};
use crate::schema::recipe::{Exchange, Invocation, Resume};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    sync::Arc,
    task::Poll,
};
use worth_id::{CommitId, Derivation, Domain};
use worth_query_decl::ProducerDecl;
use worth_relational::{DirectDisclosure, ReadView, ReadingKey, ReadsToCompare, RecordedRead};
use worth_value::Value;

type Identity = [u8; 32];

struct Request {
    question: Question,
    decl: ProducerDecl,
    key: ReadingKey,
    slot: Slot,
}

impl Request {
    fn identity(&self) -> Identity {
        self.slot.demand.identity
    }
    fn reading(&self) -> Reading<'_> {
        Reading::for_rows(self.question.1.as_bytes(), &[])
            .with_dynamic_reads()
            .with_queries()
    }
}

struct Candidate {
    cached: Arc<Cached>,
    basis: CommitId,
    selection: ReadsToCompare,
    current: bool,
}

struct Verify {
    old: Arc<Cached>,
    selection: ReadsToCompare,
    cursor: usize,
}

struct Running<'a> {
    resume: Resume<'a>,
    evidence: Rc<RefCell<Evidence>>,
    exchange: Rc<RefCell<Exchange>>,
    view: Arc<ReadView>,
}

enum Phase<'a> {
    Lookup,
    Validate(Verify),
    Run(Running<'a>),
}

struct Frame<'a> {
    request: Request,
    phase: Phase<'a>,
    children: Children,
}

#[derive(Clone)]
struct Settled {
    cached: Arc<Cached>,
    covered: bool,
}

struct Engine<'a> {
    root: &'a PinnedCore,
    disclosure: MemoDisclosure,
    persist: bool,
    work: Option<&'a Work>,
    released: Evidence,
    done: BTreeMap<Identity, Settled>,
    staged: Vec<(ReadingKey, Arc<Cached>, Reservation)>,
    saves: Saves,
    hits: Vec<(ProducerDecl, Question, CommitId)>,
}

pub(super) fn ask<W: WorthRecipe>(
    root: &PinnedCore,
    q: W::Question,
    persist: bool,
    work: Option<&Work>,
) -> Result<Reply<W>, Error> {
    let pin = root.pinned()?;
    let question = encode::<W>(q)?;
    if !pin.is_attempt() {
        pin.core.rel.track_readings(pin.branch())?;
    }
    let mut engine = Engine {
        root,
        persist,
        work,
        disclosure: MemoDisclosure::capture(pin)?,
        released: Evidence::default(),
        done: BTreeMap::new(),
        staged: Vec::new(),
        saves: Saves::default(),
        hits: Vec::new(),
    };
    let value = match engine
        .settle(question)
        .and_then(|answer| decode::<W>(&answer.cached.value))
    {
        Ok(value) => value,
        Err(error) => {
            engine.released.release(pin)?;
            return Err(error);
        }
    };
    engine.publish()?;
    Ok(value)
}

fn digest(answer: &Cached) -> Result<Identity, Error> {
    let Value::Bytes(bytes) = answer.value.as_ref() else {
        return Err(worth_relational::Error::Corrupt("recipe answer").into());
    };
    Ok(Derivation::new(Domain::Memo)
        .framed(bytes.as_bytes())
        .finish())
}

impl<'a> Engine<'a> {
    fn frame(&self, question: Question) -> Result<Frame<'a>, Error> {
        let (stamp, bytes) = &question;
        let core = &self.root.pinned.core;
        let decl = stored::producer(&core.program, stamp.name)
            .filter(|d| stored::stamp(*d) == *stamp)
            .ok_or(Error::Undeclared { name: stamp.name })?;
        persisted::reusable(decl)?;
        if !core.lowered.recipes.contains_key(stamp.name) {
            return Err(Error::ProducerUnregistered {
                producer: stamp.name,
            });
        }
        let identity = stamp.question_key(bytes);
        let binding = Derivation::new(Domain::Memo)
            .fixed(&identity)
            .framed(core.program.name().as_bytes())
            .u64(core.program.version().into())
            .fixed(&self.disclosure.posture.bytes())
            .finish();
        let demand = Demand {
            identity,
            binding: MemoBinding::new(binding),
            producer: stamp.name,
            output: None,
        };
        let slot = Slot::of(demand, self.disclosure.clone());
        let request = Request {
            question,
            decl,
            key: self.disclosure.key(identity),
            slot,
        };
        Ok(Frame {
            request,
            phase: Phase::Lookup,
            children: Children::default(),
        })
    }

    fn start(&mut self, req: &Request) -> Result<Running<'a>, Error> {
        let pin = &self.root.pinned;
        charge(self.work, 1, 0)?;
        let start =
            pin.core
                .lowered
                .recipes
                .get(req.decl.name())
                .ok_or(Error::ProducerUnregistered {
                    producer: req.decl.name(),
                })?;
        pin.core.memo.lock()?.recipe_miss();
        stats::record(pin, req.decl, &self.disclosure, &req.reading(), None)?;
        let snapshot = pin.for_producer(self.disclosure.posture, &self.disclosure.view);
        let view = snapshot.view()?;
        // Even a handled refusal must release the observations that led to it.
        self.released.views.push(view.clone());
        let evidence = Rc::new(RefCell::new(Evidence::default()));
        evidence.borrow_mut().session.recipe(req.question.0);
        let record = evidence.clone();
        let exchange = Rc::new(RefCell::new(Exchange::default()));
        let invoke = Invocation {
            schema: &pin.core.lowered,
            view: view.clone(),
            decl: req.decl,
            exchange: exchange.clone(),
            work: self.work,
            observe: Box::new(move |read| record.borrow_mut().observe(pin, read)),
        };
        let resume = pin
            .core
            .lowered
            .settlement
            .confine(std::convert::identity, || {
                start(invoke, req.question.1.clone())
            })?;
        Ok(Running {
            resume,
            evidence,
            exchange,
            view,
        })
    }

    fn settle(&mut self, q: Question) -> Result<Settled, Error> {
        let first = self.frame(q)?;
        let mut active = BTreeSet::from([first.request.identity()]);
        let mut stack = vec![first];
        let mut returned: Option<Settled> = None;
        while let Some(mut frame) = stack.pop() {
            charge(self.work, 0, 0)?;
            let id = frame.request.identity();
            let next = match self.advance(&mut frame, returned.take())? {
                Progress::Child(child) => child,
                Progress::Done(answer) => {
                    active.remove(&id);
                    // Validation and a rerun share the same answer even when
                    // it cannot leave this engine. Keep its coverage with it.
                    self.done.insert(id, answer.clone());
                    returned = Some(answer);
                    continue;
                }
            };
            stack.push(frame);
            let id = next.0.question_key(&next.1);
            if let Some(ready) = self.done.get(&id) {
                returned = Some(ready.clone());
            } else {
                if !active.insert(id) {
                    return Err(Error::CyclicProducerDependency);
                }
                stack.push(self.frame(next)?);
            }
        }
        returned.ok_or(Error::CyclicProducerDependency)
    }

    fn advance(
        &mut self,
        frame: &mut Frame<'a>,
        mut returned: Option<Settled>,
    ) -> Result<Progress, Error> {
        let pin = &self.root.pinned;
        let req = &frame.request;
        loop {
            match &mut frame.phase {
                Phase::Lookup => {
                    let Some(found) = self.candidate(req)? else {
                        frame.phase = Phase::Run(self.start(req)?);
                        continue;
                    };
                    let old = found.cached;
                    if found.current && (!self.persist || req.slot.backed(pin, &old)?) {
                        return self.finish(req, old, Origin::Current, true);
                    }
                    frame.phase = Phase::Validate(Verify {
                        old,
                        selection: found.selection,
                        cursor: 0,
                    });
                }
                Phase::Validate(check) => {
                    if let Some(step) =
                        self.validate(req, check, &mut frame.children, returned.take())?
                    {
                        return Ok(step);
                    }
                    frame.children = Children::default();
                    frame.phase = Phase::Run(self.start(req)?);
                }
                Phase::Run(run) => return self.resume(req, run, &mut frame.children, returned),
            }
        }
    }

    fn resume(
        &mut self,
        req: &Request,
        run: &mut Running<'a>,
        children: &mut Children,
        returned: Option<Settled>,
    ) -> Result<Progress, Error> {
        let pin = &self.root.pinned;
        if let Some(child) = returned {
            let mut exchange = run.exchange.borrow_mut();
            let (recipe, question) = exchange
                .request
                .take()
                .ok_or(Error::CyclicProducerDependency)?;
            run.evidence.borrow_mut().observe(
                pin,
                RecordedRead::Asked {
                    recipe,
                    question,
                    answer_digest: digest(&child.cached)?,
                },
            );
            children.include(&child);
            exchange.answer = Some(child.cached.value.clone());
        }
        let step = pin
            .core
            .lowered
            .settlement
            .confine::<_, Error>(std::convert::identity, || Ok((run.resume)()))?;
        let mut exchange = run.exchange.borrow_mut();
        if let Some(error) = exchange.failed.take() {
            return Err(error);
        }
        let Poll::Ready(value) = step else {
            return exchange
                .request
                .clone()
                .map(Progress::Child)
                .ok_or(Error::unsupported(
                    req.decl.name(),
                    "only a child question may suspend a recipe",
                ));
        };
        let value = value?;
        if exchange.request.is_some() || exchange.answer.is_some() {
            return Err(Error::CyclicProducerDependency);
        }
        let mut evidence = run.evidence.take();
        evidence.computed(pin, vec![run.view.clone()])?;
        let mut cached = Cached {
            identity: Default::default(),
            outside: Default::default(),
            publication: None,
            from: self.disclosure.commit(),
            value: Arc::new(value),
            reads: Arc::new(evidence.session.finish()),
            witnesses: evidence.witnesses,
            deadline_rows: evidence.deadline_rows,
            inputs: evidence.inputs,
            demand: req.slot.demand,
            demands: Demands::Named(Default::default()),
            direct: None,
        };
        if cached
            .reads
            .reads()
            .iter()
            .any(|read| matches!(read, RecordedRead::Asked { .. }))
        {
            cached.direct = Some(Arc::new(DirectDisclosure {
                witnesses: (*cached.witnesses).clone(),
                deadlines: (*cached.deadline_rows).clone(),
            }));
        }
        children.rebuild(&mut cached);
        drop(evidence.recording);
        self.finish(
            req,
            Arc::new(cached),
            Origin::Computed,
            children.covered && !evidence.incomplete,
        )
    }

    fn finish(
        &mut self,
        req: &Request,
        cached: Arc<Cached>,
        origin: Origin,
        covered: bool,
    ) -> Result<Progress, Error> {
        let pin = &self.root.pinned;
        let view = self.disclosure.relying(pin, &cached)?;
        let authorized = view.is_some() && self.disclosure.current(pin)?;
        let stop = charge(self.work, 0, 0).err();
        let step = child_cutoff(authorized, stop.is_some(), false, true, true, true);
        let mut covered = match retain_answer(step, covered && !self.disclosure.fenced_by_another())
        {
            Retention::Discard => return Err(stop.unwrap_or(Error::ReleaseUnavailable)),
            Retention::Local => false,
            Retention::Covered => true,
        };
        let view = view.ok_or(Error::ReleaseUnavailable)?;
        view.collect_selected(cached.deadline_rows.iter().copied())?;
        self.released.cached.push(view);
        if !matches!(origin, Origin::Computed) {
            if pin.is_attempt() {
                pin.note_recall();
            }
            self.hits
                .push((req.decl, req.question.clone(), cached.from));
        }
        if covered && !matches!(origin, Origin::Current) && !pin.is_attempt() {
            let reservation = pin.core.memo.lock()?.reserve(
                cached.units(),
                cached.answer_bytes(),
                &mut Default::default(),
            );
            if let Some(reservation) = reservation {
                if self.persist {
                    self.saves
                        .stage(req.slot.clone(), req.decl, &self.disclosure, cached.clone());
                }
                self.staged.push((req.key, cached.clone(), reservation));
            } else {
                covered = false;
            }
        }
        Ok(Progress::Done(Settled { cached, covered }))
    }

    fn publish(self) -> Result<(), Error> {
        let pin = &self.root.pinned;
        charge(self.work, 0, 0)?;
        if !self.disclosure.current(pin)? {
            return Err(Error::ReleaseUnavailable);
        }
        self.released.release(pin)?;
        if !self.saves.is_empty() {
            Slot::save(pin, self.saves)?;
            self.released.release(pin)?;
        }
        for (decl, (_, q), from) in self.hits {
            stats::record(
                pin,
                decl,
                &self.disclosure,
                &Reading::for_rows(q.as_bytes(), &[])
                    .with_dynamic_reads()
                    .with_queries(),
                Some(from),
            )?;
            pin.core.memo.lock()?.validated_hit();
        }
        let mut store = pin.core.memo.lock()?;
        for (key, cached, reservation) in self.staged {
            drop(reservation);
            store.record(key, cached);
        }
        Ok(())
    }
}

enum Progress {
    Child(Question),
    Done(Settled),
}

enum Origin {
    Current,
    Validated,
    Computed,
}

/// The obligations and publication status of this frame's ordered prefix.
struct Children {
    closure: DirectDisclosure,
    covered: bool,
}

impl Default for Children {
    fn default() -> Self {
        Self {
            closure: DirectDisclosure::default(),
            covered: true,
        }
    }
}

impl Children {
    fn include(&mut self, child: &Settled) {
        self.covered &= child.covered;
        self.closure
            .witnesses
            .extend(child.cached.witnesses.iter().cloned());
        self.closure
            .deadlines
            .extend(child.cached.deadline_rows.iter().copied());
    }

    fn rebuild(&mut self, cached: &mut Cached) {
        Arc::make_mut(&mut cached.witnesses).append(&mut self.closure.witnesses);
        Arc::make_mut(&mut cached.deadline_rows).append(&mut self.closure.deadlines);
    }
}
