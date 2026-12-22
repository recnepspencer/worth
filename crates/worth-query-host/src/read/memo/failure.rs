//! Typed callback failures share the host's memo and release protocol.
use super::{Call, Confined, Error, PinnedSnapshot, Reading};
use worth_id::RefusalKind;
use worth_query_decl::{Declares, Producer, WorthProducer};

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

/// Whether this same snapshot can answer later: storage recovers and a wait
/// cycle opens. Nothing resting on such a refusal is kept, handled or not.
fn passing(error: &Error) -> bool {
    // An execution stop here is a size bound or the call depth, the same on
    // every run. A stopped batch marks what it interrupted itself.
    let environmental = matches!(
        error.kind(),
        RefusalKind::Internal | RefusalKind::Unavailable
    ) && !matches!(error, Error::Exec(_));
    environmental || matches!(error, Error::CyclicProducerDependency)
}

impl Call {
    pub(super) fn read<T>(&self, read: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
        read().inspect_err(|error| self.refused(error))
    }

    fn refused(&self, error: &Error) {
        if passing(error) {
            self.evidence.borrow_mut().incomplete = true;
        }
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
    pub fn try_produce<W: WorthProducer, E>(
        &self,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, E>,
    ) -> Result<W::Output, Failure<E>>
    where
        P: Declares<Producer, W>,
    {
        self.pinned();
        self.produce_memo::<W, _>(
            reading,
            |r| produce(r).map_err(Failure::Callback),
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
    pub fn try_produce<W: WorthProducer, E>(
        &self,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, E>,
    ) -> Result<W::Output, Failure<E>>
    where
        P: Declares<Producer, W>,
    {
        self.child::<W, _>(reading, true, |r| produce(r).map_err(Failure::Callback))
            .inspect_err(|failure| match failure {
                Failure::Host(error) => self.call.refused(error),
                Failure::Callback(_) => self.call.evidence.borrow_mut().incomplete = true,
            })
    }
}
