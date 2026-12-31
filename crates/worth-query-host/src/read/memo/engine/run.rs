//! Runs one recipe on its own view of the pin, and answers what it asks.
use std::cell::RefCell;
use std::sync::{Arc, Mutex};

use worth_exec::{BatchRun, ChargedBytes, Work};
use worth_query_decl::{ProducerDecl, Reproducibility};
use worth_relational::{DirectDisclosure, RecordedRead};
use worth_value::Value;

use super::publish::{Children, Finding};
use super::{lock, Body, Descent, Ended, Engine, Frame, Left, Mode, Request, Settled, SHALLOW};
use crate::error::Demanded;
use crate::home::{Asks, Call, Evidence, Pinned, Question};
use crate::memo::stored::Input;
use crate::memo::{Cached, MemoStore, Witness};
use crate::read::memo::stats;
use crate::Error;

/// Recipes one fresh stack holds, and the stack it takes.
const DEEP: u32 = 48;
const STACK: usize = 24 << 20;
/// Recipes that may run inside one another in one request. Threads, not the
/// questions, run out beyond it.
const MAX_DEPTH: u64 = 1 << 14;

/// What a run is told of the declaration it answers for.
#[derive(Clone, Copy)]
pub(in crate::read::memo) struct Kind {
    pub(in crate::read::memo) decl: ProducerDecl,
    pub(in crate::read::memo) typed: bool,
    pub(in crate::read::memo) traced: bool,
}

/// An answer just computed, with what it was computed from.
pub(in crate::read::memo) struct Computed {
    value: Value,
    evidence: Evidence,
    children: Children,
    dirty: bool,
    nested: bool,
}

impl Computed {
    /// Whether every read behind the answer is recorded.
    pub(in crate::read::memo) fn complete(&self) -> bool {
        !self.evidence.incomplete && self.children.covered
    }
}

/// What the questions of one run left it.
#[derive(Default)]
struct Asked {
    children: Children,
    left: Left,
    dirty: bool,
    nested: bool,
}

/// The first refusal in asking order. Without a position the batch stopped.
struct Refused {
    at: Option<usize>,
    ended: Ended,
}

impl From<worth_exec::Error> for Refused {
    fn from(stop: worth_exec::Error) -> Self {
        let at = if let worth_exec::Error::WorkerPanicked { index } = stop {
            Some(index)
        } else {
            None
        };
        Self {
            at,
            ended: stop.into(),
        }
    }
}

/// One question of a batch, with what its last run left.
struct Piece<'q> {
    at: usize,
    question: &'q Question,
    run: BatchRun,
    left: Mutex<Left>,
}

impl Engine<'_> {
    /// Settles `frame` by running its recipe, or `body` in its place.
    pub(super) fn run(
        &self,
        at: &Descent<'_>,
        frame: &mut Frame<'_>,
        body: Option<&mut Body<'_>>,
        left: &mut Left,
    ) -> Result<Settled, Ended> {
        frame.check = None;
        let request = &frame.request;
        let counted = !matches!(self.mode, Mode::Private { .. });
        if counted && !self.pinned.is_attempt() {
            if !request.decl.requires_fresh_occurrence() {
                self.memo().lock().map_err(Error::from)?.recipe_miss();
            }
            let identity = request.identity();
            stats::ran(self.pinned, request.decl, &self.disclosure, identity)?;
        }
        let (computed, cost) = match body {
            Some(body) => (self.execute(at, request.kind(), body, left), None),
            None if at.depth > 0 && at.work.policy().max_workers().get() > 1 => {
                at.work.record_cost(|| self.installed(at, request, left))
            }
            None => (self.installed(at, request, left), None),
        };
        if counted && (computed.is_ok() || computed.as_ref().is_err_and(|e| e.stop().is_some())) {
            let declined = computed.as_ref().ok().map(|answer| {
                request.kind().typed && crate::read::memo::asking::declined(&answer.value)
            });
            stats::attempted(
                self.pinned,
                request.decl,
                &self.disclosure,
                request.identity(),
                declined,
                &mut left.pending,
            )?;
        }
        let mut computed = computed?;
        frame.recording = std::mem::take(&mut computed.evidence.recording);
        frame.dirty |= computed.dirty;
        // Another run may observe something else, so nothing tells when an
        // observation stops holding, however it was recorded.
        let observes = request.decl.reproducibility_posture() == Reproducibility::Observational;
        let fresh = observes || (counted && request.decl.requires_fresh_occurrence());
        let covered = computed.complete() && !fresh;
        let nested = computed.nested;
        let cached = Arc::new(self.cached(&frame.request, computed));
        let finding = Finding {
            view: self.observing(&cached)?,
            cached,
            from: None,
            covered,
            record: true,
            save: self.mode == Mode::Persist,
            ran: true,
        };
        let mut settled = self.finish(at, frame, finding, left)?;
        if crate::kernel::replayable_leaf(settled.covered, nested) {
            settled.cost = cost;
        }
        Ok(settled)
    }

    fn cached(&self, request: &Request, computed: Computed) -> Cached {
        let Computed {
            value,
            evidence,
            children,
            ..
        } = computed;
        let reads = Arc::new(evidence.session.finish());
        let direct = reads.asked().then(|| {
            Arc::new(DirectDisclosure {
                witnesses: evidence.witnesses.clone(),
                deadlines: evidence.deadline_sources.clone(),
            })
        });
        let mut cached = Cached {
            direct,
            identity: Arc::default(),
            outside: std::sync::OnceLock::default(),
            from: self.disclosure.commit(),
            value: Arc::new(value),
            reads,
            witnesses: Arc::new(evidence.witnesses),
            deadline_sources: Arc::new(evidence.deadline_sources),
            inputs: Arc::new(evidence.inputs),
            demand: request.slot.demand,
        };
        children.add_to(&mut cached);
        cached
    }

    /// Runs the installed recipe, on a fresh stack once this one may hold no
    /// more of them.
    fn installed(
        &self,
        at: &Descent<'_>,
        request: &Request,
        left: &mut Left,
    ) -> Result<Computed, Ended> {
        if at.depth >= MAX_DEPTH {
            let ceiling = worth_exec::Error::WorkCeilingReached { ceiling: MAX_DEPTH };
            return Err(ceiling.into());
        }
        at.work.charge(1, ChargedBytes::ZERO)?;
        self.ran();
        let run = |at: &Descent<'_>, left: &mut Left| {
            let question = request.question.1.as_bytes();
            let mut recipe =
                |call: &Call<'_>, on: &Arc<Pinned>| (request.recipe.run)(call, on, question);
            self.execute(at, request.kind(), &mut recipe, left)
        };
        if at.room > 0 {
            return run(at, left);
        }
        let forked = MemoStore::fork(self.memo())?;
        let (dues, depth) = (at.dues.clone(), at.depth);
        at.work.on_fresh_stack(STACK, |work| {
            let _entered = forked.enter();
            let at = Descent {
                work,
                dues,
                room: DEEP,
                depth,
            };
            run(&at, left)
        })
    }

    /// Runs `body` as the callback of `kind`: confined to a view of its own,
    /// which records what it reads, and to the request's work.
    pub(in crate::read::memo) fn execute(
        &self,
        at: &Descent<'_>,
        kind: Kind,
        body: &mut Body<'_>,
        left: &mut Left,
    ) -> Result<Computed, Ended> {
        let pinned = self.pinned;
        self.admit_labels(kind.decl)?;
        let snapshot =
            Arc::new(pinned.for_producer(self.disclosure.posture, &self.disclosure.view));
        let mut evidence = Evidence::default();
        (evidence.session).recipe(crate::memo::stored::stamp(kind.decl));
        let evidence = RefCell::new(evidence);
        let asked = RefCell::new(Asked::default());
        let inside = Descent {
            work: at.work,
            dues: at.dues.clone(),
            room: at.room.saturating_sub(1),
            depth: at.depth.saturating_add(1),
        };
        let below = |asks: Asks<'_>| self.below(&inside, kind.traced, asks, (&asked, &evidence));
        let call = Call::new(at.work, (kind.typed, kind.traced), &evidence, &below);
        call.running().map_err(Demanded::Stopped)?;
        let refusals = at.work.refusals();
        let before = refusals.seen();
        let settlement = &pinned.core.lowered.settlement;
        let produced = settlement.confine(Ended::from, || body(&call, &snapshot));
        let hidden = refusals.seen() != before;
        // The callback may have carried on past the stop and answered.
        let running = call.running();
        let produced = match (running, call.ended.take()) {
            (_, Some(ended)) => Err(ended),
            (Err(stop), None) => Err(Demanded::Stopped(stop)),
            (Ok(()), None) => produced,
        };
        // Still set after a run whose child panicked under a handler.
        let unwound = call.asking.get();
        let asked = asked.into_inner();
        left.append(asked.left);
        let mut evidence = evidence.into_inner();
        if !pinned.records() {
            evidence.incomplete = true;
        } else {
            let own = snapshot.answer_views()?;
            evidence.incomplete |= hidden || unwound || own.len() != 1;
            if self.mode == (Mode::Private { answering: true }) {
                self.answer_rows(kind.decl, &own, &mut evidence)?;
            }
            if !self.inspecting_history() {
                evidence.incomplete |= own.iter().any(|view| crate::home::head_decides(view));
            }
            evidence.absorb(pinned, &own)?;
            left.observed.extend(own);
        }
        Ok(Computed {
            value: produced?,
            evidence,
            children: asked.children,
            dirty: asked.dirty,
            nested: asked.nested,
        })
    }

    /// A producer that settles rows is granted labelled fields one by one.
    fn admit_labels(&self, decl: ProducerDecl) -> Result<(), Error> {
        if !decl.is_required() || decl.memo_footprint().is_some() {
            return Ok(());
        }
        let granted = decl.label_fields();
        for row in decl.read_set() {
            let Some(entity) = self.pinned.core.program.entity(row) else {
                continue;
            };
            let withheld = entity.field_decls().iter().enumerate().any(|(i, field)| {
                field.contains_label()
                    && !granted.iter().any(|id| id.row() == row && id.index() == i)
            });
            if withheld {
                return Err(Error::OutsideFootprint {
                    reading: decl.name(),
                    reduction: None,
                    row,
                });
            }
        }
        Ok(())
    }

    /// An answer written to the branch rests on ordinary rights to every row
    /// any recipe behind it read.
    fn answer_rows(
        &self,
        decl: ProducerDecl,
        own: &[Arc<worth_relational::ReadView>],
        evidence: &mut Evidence,
    ) -> Result<(), Error> {
        for view in own {
            let rows = view.answer_rows().ok_or(Error::unsupported(
                decl.name(),
                "the question requires row disclosure",
            ))?;
            for (entity, scope, needed) in rows {
                let needed = needed.stored();
                evidence.witness(
                    self.pinned,
                    Witness {
                        entity,
                        scope,
                        needed,
                    },
                );
            }
        }
        Ok(())
    }

    /// Answers what a running recipe asks. The recipe records one edge for
    /// each answer, and none of what is behind it.
    fn below(
        &self,
        at: &Descent<'_>,
        traced: bool,
        asks: Asks<'_>,
        (asked, evidence): (&RefCell<Asked>, &RefCell<Evidence>),
    ) -> Result<Vec<Arc<Value>>, Ended> {
        let mut left = Left::default();
        asked.borrow_mut().nested = true;
        let (questions, answers) = match asks {
            Asks::Node(node, evaluate) => {
                let mut body = |_: &Call<'_>, _: &Arc<Pinned>| evaluate().map_err(Ended::from);
                let settled = self.node(at, &node, &mut body, &mut left);
                let mut asked = asked.borrow_mut();
                asked.left.append(left);
                // A node is named by all it is computed from, so the reads
                // of the recipe that named it say when it no longer holds.
                let settled = settled?;
                asked.dirty |= settled.publication.is_some();
                return Ok(vec![settled.cached.value.clone()]);
            }
            Asks::Questions(questions) => {
                let answers = match questions.as_slice() {
                    [question] => (self.request(question).map_err(Ended::from))
                        .and_then(|request| self.one(at, request, None, &mut left))
                        .map(|settled| vec![settled]),
                    questions => self.each(at, questions, &mut left),
                };
                (questions, answers)
            }
        };
        let mut asked = asked.borrow_mut();
        asked.left.append(left);
        let mut values = Vec::with_capacity(questions.len());
        for ((recipe, question), settled) in questions.into_iter().zip(answers?) {
            asked.dirty |= settled.publication.is_some();
            asked.children.settled(&settled);
            let mut evidence = evidence.borrow_mut();
            if traced && let Some((row, field)) = settled.cached.demand.output {
                evidence.input(self.pinned, Input::Child(row, field));
            }
            // An equal answer cannot certify an old method. Preserve method
            // identity through every level, leaving the reads on their own nodes.
            if self.pinned.records() && !evidence.incomplete {
                for stamp in settled.cached.reads.recipes() {
                    evidence.session.recipe(*stamp);
                }
            }
            let answer_digest = settled.digest;
            evidence.observe(
                self.pinned,
                RecordedRead::Asked {
                    recipe,
                    question,
                    answer_digest,
                },
            );
            values.push(settled.cached.value.clone());
        }
        Ok(values)
    }

    /// Settles a question its caller computes from what the question names.
    pub(in crate::read::memo) fn node(
        &self,
        at: &Descent<'_>,
        node: &Question,
        body: &mut Body<'_>,
        left: &mut Left,
    ) -> Result<Settled, Ended> {
        let node = self.request(node)?;
        self.one(at, node, Some(body), left)
    }

    fn one(
        &self,
        at: &Descent<'_>,
        request: Request,
        body: Option<&mut Body<'_>>,
        left: &mut Left,
    ) -> Result<Settled, Ended> {
        let (settled, lead) = self.settle(at, request, body, left)?;
        self.deliver(lead, &settled);
        Ok(settled)
    }

    /// Settles independent questions on the workers to spare, and leaves
    /// what a loop over them in asking order leaves.
    fn each(
        &self,
        at: &Descent<'_>,
        questions: &[Question],
        left: &mut Left,
    ) -> Result<Vec<Settled>, Ended> {
        // Schedule each reusable question at its first position. Otherwise a
        // later copy can win the flight, forcing the earlier one to rerun
        // to settle its work debt. Keep every position for the recorded asks.
        let Some(first) = questions.first() else {
            return Ok(Vec::new());
        };
        let decl = self.pinned.core.installed.recipes.get(&first.0)?.decl;
        let mut positions = std::collections::BTreeMap::new();
        let mut unique = Vec::new();
        let mut order = Vec::with_capacity(questions.len());
        for question in questions {
            let index = if decl.requires_fresh_occurrence() {
                unique.len()
            } else {
                *positions
                    .entry(question.0.question_key(&question.1))
                    .or_insert(unique.len())
            };
            let repeat = index < unique.len();
            if !repeat {
                unique.push(question);
            }
            order.push((index, repeat));
        }
        let pieces: Vec<_> = (unique.into_iter().enumerate())
            .map(|(at, question)| Piece {
                at,
                question,
                run: BatchRun::default(),
                left: Mutex::default(),
            })
            .collect();
        let forked = MemoStore::fork(self.memo())?;
        // A worker's own stack may be smaller than the one asking.
        let caller = std::thread::current().id();
        let (dues, available, depth) = (&at.dues, at.room, at.depth);
        let settle = |work: &Work, piece: &Piece<'_>| {
            let room = crate::kernel::stack_room(
                std::thread::current().id() == caller,
                available,
                SHALLOW,
            );
            let _entered = forked.enter();
            let at = Descent {
                work,
                dues: dues.start(&piece.run),
                room,
                depth,
            };
            let mut left = Left::default();
            let answer = (self.request(piece.question).map_err(Ended::from))
                .and_then(|request| self.one(&at, request, None, &mut left));
            piece.run.spent(work);
            *lock(&piece.left) = left;
            answer.map_err(|ended| Refused {
                at: Some(piece.at),
                ended,
            })
        };
        let runs = pieces.iter().map(|piece| piece.run.clone()).collect();
        let mut settling = dues.settling(runs);
        let answers = (at.work)
            .map_ordered_checked(&pieces, settle, |piece: &Piece<'_>| settling(&piece.run));
        // A loop never reaches the questions after its refusal.
        let reached = match &answers {
            Err(Refused { at: Some(at), .. }) => at.saturating_add(1),
            _ => usize::MAX,
        };
        for piece in pieces.into_iter().take(reached) {
            left.append(std::mem::take(&mut *lock(&piece.left)));
        }
        let answers = answers.map_err(|refused| refused.ended)?;
        order
            .into_iter()
            .map(|(index, repeat)| {
                let answer = answers.get(index).ok_or(Error::ObservationUnavailable)?;
                if repeat {
                    left.repeated(decl, &answer.cached);
                }
                Ok(answer.clone())
            })
            .collect()
    }
}

impl Request {
    pub(super) fn kind(&self) -> Kind {
        Kind {
            decl: self.decl,
            typed: self.recipe.typed,
            traced: self.recipe.traced,
        }
    }
}
