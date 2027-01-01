//! Runs one recipe on its own view of the pin, and answers what it asks.
use std::cell::RefCell;
use std::sync::{Arc, Mutex};

use worth_exec::{ChargedBytes, Work};
use worth_query_decl::{lowering::ProducerDecl, lowering::Reproducibility};
use worth_relational::{DirectDisclosure, RecordedRead};
use worth_value::Value;

use super::publish::{Children, Finding};
use super::{lock, Body, Descent, Ended, Engine, Frame, Left, Mode, Request, Settled, SHALLOW};
use crate::home::{Asks, Call, Evidence, Pinned, Question};
use crate::read::answers::stats;
use crate::Error;
use worth_query_runtime::Demanded;
use worth_query_runtime::StoredInput as Input;
use worth_query_runtime::{Cached, MemoStore, Witness};

/// Recipes one fresh stack holds, and the stack it takes.
const DEEP: u32 = 48;
const STACK: usize = 24 << 20;
/// Recipes that may run inside one another in one request. Threads, not the
/// questions, run out beyond it.
const MAX_DEPTH: u64 = 1 << 14;

/// What a run is told of the declaration it answers for.
#[derive(Clone, Copy)]
pub(in crate::read::answers) struct Kind {
    pub(in crate::read::answers) decl: ProducerDecl,
    pub(in crate::read::answers) typed: bool,
    pub(in crate::read::answers) traced: bool,
}

/// An answer just computed, with what it was computed from.
pub(in crate::read::answers) struct Computed<T = Value> {
    pub(in crate::read::answers) value: T,
    pub(in crate::read::answers) evidence: Evidence,
    children: Children,
    dirty: bool,
    nested: bool,
}

impl<T> Computed<T> {
    /// Whether every read behind the answer is recorded.
    pub(in crate::read::answers) fn complete(&self) -> bool {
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
            Some(body) => (self.execute(at, Some(request.kind()), body, left), None),
            None if at.depth > 0 && at.work.policy().max_workers().get() > 1 => {
                at.work.record_cost(|| self.installed(at, request, left))
            }
            None => (self.installed(at, request, left), None),
        };
        if counted && (computed.is_ok() || computed.as_ref().is_err_and(|e| e.stop().is_some())) {
            let declined = computed.as_ref().ok().map(|answer| {
                request.kind().typed && crate::read::answers::asking::declined(&answer.value)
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
        if worth_query_runtime::replayable_leaf(settled.covered, nested) {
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
            self.execute(at, Some(request.kind()), &mut recipe, left)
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
    pub(in crate::read::answers) fn execute<T>(
        &self,
        at: &Descent<'_>,
        kind: Option<Kind>,
        body: &mut Body<'_, T>,
        left: &mut Left,
    ) -> Result<Computed<T>, Ended> {
        let pinned = self.pinned;
        let mut evidence = Evidence::default();
        if let Some(kind) = kind {
            self.admit_labels(kind.decl)?;
            evidence
                .session
                .recipe(worth_query_runtime::stored_stamp(kind.decl));
        }
        let traced = kind.is_some_and(|kind| kind.traced);
        let typed = kind.is_some_and(|kind| kind.typed);
        let snapshot =
            Arc::new(pinned.for_producer(self.disclosure.posture, &self.disclosure.view));
        let evidence = RefCell::new(evidence);
        let asked = RefCell::new(Asked::default());
        let inside = Descent {
            work: at.work,
            dues: at.dues.clone(),
            room: at.room.saturating_sub(1),
            depth: at.depth.saturating_add(1),
        };
        let below = |asks: Asks<'_>| self.below(&inside, traced, asks, (&asked, &evidence));
        let call = Call::new(at.work, (typed, traced), &evidence, &below);
        call.running().map_err(Demanded::Stopped)?;
        let refusals = at.work.refusals();
        let before = refusals.seen();
        let lowered = &pinned.core.lowered;
        let produced = lowered.confinement().confine(
            |error| Ended::from(crate::Error::from(error)),
            || body(&call, &snapshot),
        );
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
            if let Some(kind) = kind
                && self.mode == (Mode::Private { answering: true })
            {
                self.answer_rows(kind.decl, &own, &mut evidence)?;
            }
            if !self.inspecting_history() {
                evidence.incomplete |= own.iter().any(|view| crate::home::head_decides(view));
            }
            evidence.absorb(pinned, &own)?;
            left.observed.extend(own);
        }
        let value = match produced {
            Ok(value) => value,
            Err(stop) => {
                if at.depth == 0 && !evidence.incomplete && asked.children.covered {
                    left.refused = Some(Arc::new(evidence.session.finish()));
                }
                return Err(stop);
            }
        };
        Ok(Computed {
            value,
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
        for row in decl.inputs().rows {
            let Some(entity) = self.pinned.core.program.entity(row) else {
                continue;
            };
            let withheld = entity.field_decls().iter().enumerate().any(|(i, field)| {
                field.contains_label()
                    && !granted.iter().any(|id| id.row() == row && id.index() == i)
            });
            if withheld {
                return Err(worth_query_runtime::error_from_inner(
                    worth_query_runtime::ErrorInner::OutsideFootprint {
                        reading: decl.name(),
                        reduction: None,
                        row,
                    },
                ));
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

mod children;
