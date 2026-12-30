//! What a demand without an answer ended with, and what its caller may do
//! about it. A stop ends every demand around it, whoever handles it.
use worth_exec::{ExecutionStop, Work};
use worth_id::RefusalKind;
use worth_query_decl::NoRefusal;
use worth_relational::Stop;

use super::{Call, Confined, Error};

/// Why a demand has no answer. None of these is cached or shared.
#[derive(Clone, Debug)]
pub enum Demanded<R> {
    /// The producer refused its question, in the refusal it declares. Every
    /// run on this snapshot repeats it, so a caller may answer around it.
    Refused(R),
    /// The request met its budget or was cancelled, or a callback panicked.
    Stopped(ExecutionStop),
    /// The home refused, or a read did, even one the callback handled.
    Host(Error),
}

impl<R> From<Error> for Demanded<R> {
    fn from(error: Error) -> Self {
        match error.interruption() {
            Some(Stop::Execution(stop)) => Self::Stopped(stop),
            Some(Stop::Storage) | None => Self::Host(error),
        }
    }
}

impl<R> From<worth_exec::Error> for Demanded<R> {
    fn from(stop: worth_exec::Error) -> Self {
        Self::Stopped(stop.stop())
    }
}

impl<R> From<worth_query_decl::Error> for Demanded<R> {
    fn from(error: worth_query_decl::Error) -> Self {
        Self::Host(error.into())
    }
}

impl<R> From<worth_value::Error> for Demanded<R> {
    fn from(error: worth_value::Error) -> Self {
        Self::Host(error.into())
    }
}

impl From<Demanded<NoRefusal>> for Error {
    fn from(demanded: Demanded<NoRefusal>) -> Self {
        match demanded {
            Demanded::Refused(never) => match never {},
            Demanded::Stopped(stop) => Self::DemandStopped(stop),
            Demanded::Host(error) => error,
        }
    }
}

impl Demanded<NoRefusal> {
    /// The same, for a caller that declares a refusal of its own.
    pub fn widen<R>(self) -> Demanded<R> {
        match self {
            Self::Refused(never) => match never {},
            Self::Stopped(stop) => Demanded::Stopped(stop),
            Self::Host(error) => Demanded::Host(error),
        }
    }
}

impl<R> Demanded<R> {
    /// The stop that ended the demand, if one did.
    pub fn stop(&self) -> Option<ExecutionStop> {
        match self {
            Self::Stopped(stop) => Some(*stop),
            Self::Refused(_) | Self::Host(_) => None,
        }
    }
}

/// Whether this same snapshot can answer later: storage recovers, a wait
/// cycle opens and another request has another budget, all of which are
/// `Unavailable`, and faults are mended. Nothing resting on such a refusal
/// is kept, handled or not. The store's refusals are told by their origin,
/// since an attachment gone missing is `NotFound` like a row this commit
/// never had.
fn passing(error: &Error) -> bool {
    let environmental = matches!(
        error.kind(),
        RefusalKind::Internal | RefusalKind::Unavailable
    );
    matches!(error, Error::Store(_))
        || environmental
        || matches!(error, Error::CyclicProducerDependency)
}

/// Whether the request itself stopped, so no enclosing demand can answer. A
/// nested scope's stop is local: the work around the scope may go on.
fn ends_request(stop: ExecutionStop) -> bool {
    match stop {
        ExecutionStop::BudgetExceeded | ExecutionStop::Cancelled | ExecutionStop::TimedOut => true,
        ExecutionStop::WorkerPanicked | ExecutionStop::NestedBudgetExceeded => false,
    }
}

impl Call<'_> {
    pub(super) fn read<T>(&self, read: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
        read().inspect_err(|error| self.refused(error))
    }

    fn refused(&self, error: &Error) {
        if let Some(Stop::Execution(stop)) = error.interruption() {
            return self.stopped(stop);
        }
        // A typed child refused before observing the requested data. A
        // parent handling that refusal cannot retain its fallback.
        if passing(error) || (self.typed && matches!(error, Error::OutsideFootprint { .. })) {
            self.evidence.borrow_mut().incomplete = true;
        }
        self.settled(error);
    }

    /// Records how a demand under this one ended. Its own refusal is an
    /// answer this caller may build on.
    pub(super) fn ended<T, R>(&self, answer: Result<T, Demanded<R>>) -> Result<T, Demanded<R>> {
        match &answer {
            Ok(_) | Err(Demanded::Refused(_)) => {}
            Err(Demanded::Stopped(stop)) => self.stopped(*stop),
            Err(Demanded::Host(error)) => self.refused(error),
        }
        answer
    }

    /// Records a stop. One of the request ends this demand, typed or not,
    /// over any refusal the callback already handled, and nothing around a
    /// stop is kept: another request may have the budget.
    pub(super) fn stopped(&self, stop: ExecutionStop) {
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
    pub(super) fn settled(&self, error: &Error) {
        if self.typed {
            self.ended
                .borrow_mut()
                .get_or_insert_with(|| Demanded::from(error.clone()));
        }
    }

    /// Ends this demand with the first stop its work met, if any, whether or
    /// not the callback carried on past it.
    pub(super) fn running(&self) -> Result<(), ExecutionStop> {
        self.work.require_running().map_err(|error| {
            let stop = error.stop();
            self.stopped(stop);
            stop
        })
    }
}

impl<P> Confined<'_, P> {
    /// Lends the work of the request demanding this answer, for a callback
    /// that was handed none. A stop it met ends this demand and every one
    /// around it, whatever `run` answers.
    pub fn with_work<T, R>(
        &self,
        run: impl FnOnce(&Confined<'_, P>, &Work) -> Result<T, Demanded<R>>,
    ) -> Result<T, Demanded<R>> {
        let call = self.inner.call;
        call.running().map_err(Demanded::Stopped)?;
        let answer = run(self, call.work);
        call.running().map_err(Demanded::Stopped)?;
        call.ended(answer)
    }
}
