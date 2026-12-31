//! One run of one recipe, and how whatever it met ends it. A refusal it may
//! answer around leaves the run open. A stop of the request never does.
use std::cell::{Cell, RefCell};
use std::sync::Arc;

use worth_exec::{ExecutionStop, Work};
use worth_id::RefusalKind;
use worth_query_decl::lowering::NoRefusal;
use worth_value::Value;

use super::{Evidence, Question};
use crate::error::Demanded;
use crate::Error;

/// What a run may ask of the request it runs under.
pub enum Asks<'a> {
    /// Installed questions, answered in this order.
    Questions(Vec<Question>),
    /// One node of a relation fold, named by all it is computed from.
    Node(Question, &'a mut dyn FnMut() -> Result<Value, Error>),
}

/// Answers what a run asked, one value for each.
pub type Below<'c> = dyn Fn(Asks<'_>) -> Result<Vec<Arc<Value>>, Demanded<NoRefusal>> + 'c;
// v2-guard: plain-data
pub struct Call<'c> {
    /// The request's work, on the piece running this recipe.
    pub work: &'c Work,
    pub typed: bool,
    pub traced: bool,
    // What overrides the callback's answer. A stop of the request always does.
    pub ended: RefCell<Option<Demanded<NoRefusal>>>,
    pub evidence: &'c RefCell<Evidence>,
    // Still set after a run whose child panicked under a handler.
    pub asking: Cell<bool>,
    below: &'c Below<'c>,
}

/// Whether this same snapshot can answer later: storage recovers, a wait
/// cycle opens and another request has another budget, all of which are
/// `Unavailable`, and faults are mended. Nothing resting on such a refusal
/// is kept, handled or not. The store's refusals are told by their origin,
/// since an attachment gone missing is `NotFound` like a row this commit
/// never had.
pub fn passing(error: &Error) -> bool {
    let environmental = matches!(
        error.kind(),
        RefusalKind::Internal | RefusalKind::Unavailable
    );
    matches!(
        crate::error::error_inner(error),
        crate::error::ErrorInner::Store(_)
    ) || environmental
        || matches!(
            crate::error::error_inner(error),
            crate::error::ErrorInner::CyclicProducerDependency
        )
}

/// Whether the request itself stopped, so no enclosing recipe can answer. A
/// nested scope's stop is local: the work around the scope may go on.
pub fn ends_request(stop: ExecutionStop) -> bool {
    match stop {
        ExecutionStop::BudgetExceeded | ExecutionStop::Cancelled | ExecutionStop::TimedOut => true,
        ExecutionStop::WorkerPanicked | ExecutionStop::NestedBudgetExceeded => false,
    }
}

impl<'c> Call<'c> {
    pub fn new(
        work: &'c Work,
        (typed, traced): (bool, bool),
        evidence: &'c RefCell<Evidence>,
        below: &'c Below<'c>,
    ) -> Self {
        Self {
            work,
            typed,
            traced,
            ended: RefCell::default(),
            evidence,
            asking: Cell::default(),
            below,
        }
    }

    /// Asks for `asks` under this run. One of them that has no answer leaves
    /// nothing to compare later, so nothing resting on it is kept.
    pub fn ask(&self, asks: Asks<'_>) -> Result<Vec<Arc<Value>>, Demanded<NoRefusal>> {
        self.running().map_err(Demanded::Stopped)?;
        self.asking.set(true);
        let answers = (self.below)(asks);
        self.asking.set(false);
        if answers.is_err() {
            self.evidence.borrow_mut().incomplete = true;
        }
        self.ended(answers)
    }

    pub fn read<T>(&self, read: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
        read().inspect_err(|error| self.refused(error))
    }

    fn refused(&self, error: &Error) {
        if let Some(stop) = error
            .interruption()
            .and_then(crate::error::Interruption::execution_stop)
        {
            return self.stopped(stop);
        }
        // Refused before observing the requested data. An answer around it
        // has nothing that could tell when it goes stale.
        if passing(error)
            || (self.typed
                && matches!(
                    crate::error::error_inner(error),
                    crate::error::ErrorInner::OutsideFootprint { .. }
                ))
        {
            self.evidence.borrow_mut().incomplete = true;
        }
        self.settled(error);
    }

    /// Records how work under this run ended. Its own refusal is an answer
    /// this caller may build on.
    pub fn ended<T, R>(&self, answer: Result<T, Demanded<R>>) -> Result<T, Demanded<R>> {
        match &answer {
            Ok(_) | Err(Demanded::Refused(_)) => {}
            Err(Demanded::Stopped(stop)) => self.stopped(*stop),
            Err(Demanded::Host(error)) => self.refused(error),
        }
        answer
    }

    /// Records a stop. One of the request ends this run, typed or not, over
    /// any refusal the callback already handled, and nothing around a stop
    /// is kept: another request may have the budget.
    pub fn stopped(&self, stop: ExecutionStop) {
        self.evidence.borrow_mut().incomplete = true;
        let mut ended = self.ended.borrow_mut();
        let first = ended.as_ref().and_then(Demanded::stop);
        if ends_request(stop) {
            if !first.is_some_and(ends_request) {
                *ended = Some(Demanded::Stopped(stop));
            }
        } else if self.typed {
            ended.get_or_insert(Demanded::Stopped(stop));
        }
    }

    /// Records a refusal every run on this snapshot repeats.
    pub fn settled(&self, error: &Error) {
        if self.typed {
            self.ended
                .borrow_mut()
                .get_or_insert_with(|| Demanded::from(error.clone()));
        }
    }

    /// Ends this run with the first stop its work met, if any, whether or
    /// not the callback carried on past it.
    pub fn running(&self) -> Result<(), ExecutionStop> {
        self.work.require_running().map_err(|error| {
            let stop = error.stop();
            self.stopped(stop);
            stop
        })
    }
}
