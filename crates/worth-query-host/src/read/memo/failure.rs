//! Typed callback failures share the host's memo and release protocol.
use super::{Call, Confined, Error, PinnedSnapshot, Reading};
use worth_exec::ExecutionStop;
use worth_id::RefusalKind;
use worth_query_decl::{Declares, Producer, WorthProducer};
use worth_relational::Stop;

/// A refused production. Only a successfully released value can be cached.
#[derive(Debug)]
pub enum Failure<E> {
    /// A host operation failed, including a confined read the callback handled.
    Host(Error),
    /// The callback refused its inputs without a host refusal.
    Callback(E),
}

impl<E> From<Error> for Failure<E> {
    fn from(error: Error) -> Self {
        Self::Host(error)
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
fn ends_request(error: &Error) -> bool {
    match error.interruption() {
        Some(Stop::Execution(
            ExecutionStop::BudgetExceeded | ExecutionStop::Cancelled | ExecutionStop::TimedOut,
        )) => true,
        Some(
            Stop::Execution(ExecutionStop::WorkerPanicked | ExecutionStop::NestedBudgetExceeded)
            | Stop::Storage,
        )
        | None => false,
    }
}

impl Call {
    pub(super) fn read<T>(&self, read: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
        read().inspect_err(|error| self.refused(error))
    }

    fn refused(&self, error: &Error) {
        // A typed child refused before observing the requested data. A
        // parent handling that refusal cannot retain its fallback.
        if passing(error) || (self.typed && matches!(error, Error::OutsideFootprint { .. })) {
            self.evidence.borrow_mut().incomplete = true;
        }
        if ends_request(error) {
            return self.stopped(error);
        }
        self.settled(error);
    }

    /// Records the stop that ends this demand, typed or not, over any
    /// refusal the callback already handled.
    pub(super) fn stopped(&self, error: &Error) {
        let mut refusal = self.refusal.borrow_mut();
        if !refusal.as_ref().is_some_and(ends_request) {
            *refusal = Some(error.clone());
        }
    }

    /// Records a refusal every run on this snapshot repeats.
    pub(super) fn settled(&self, error: &Error) {
        if self.typed {
            self.refusal
                .borrow_mut()
                .get_or_insert_with(|| error.clone());
        }
    }
}

impl<P> PinnedSnapshot<P> {
    /// Produce with a domain refusal. A failed confined read or release
    /// takes precedence even when the callback translates the error.
    #[inline]
    pub fn try_produce<W: WorthProducer, E>(
        &self,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, E>,
    ) -> Result<W::Output, Failure<E>>
    where
        P: Declares<Producer, W>,
    {
        self.pinned()?;
        self.inner.produce_owned::<W, _>(
            reading,
            |inner| produce(&Confined::new(inner)).map_err(Failure::Callback),
            &mut Call {
                typed: true,
                ..Call::default()
            },
        )
    }
}

impl<P> Confined<'_, P> {
    /// Demand a typed child. A handled callback failure cannot establish
    /// a reusable parent answer. Host failures propagate to typed ancestors.
    #[inline]
    pub fn try_produce<W: WorthProducer, E>(
        &self,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, E>,
    ) -> Result<W::Output, Failure<E>>
    where
        P: Declares<Producer, W>,
    {
        self.inner
            .child::<W, _>(reading, true, |inner| {
                produce(&Confined::new(inner)).map_err(Failure::Callback)
            })
            .inspect_err(|failure| match failure {
                Failure::Host(error) => self.inner.call.refused(error),
                Failure::Callback(_) => self.inner.call.evidence.borrow_mut().incomplete = true,
            })
    }
}
