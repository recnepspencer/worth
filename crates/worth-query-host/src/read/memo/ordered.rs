//! Independent nested demands on the workers of the caller's [`Work`],
//! answered and recorded exactly as a serial loop over them would be.
use std::sync::{Mutex, PoisonError};

use worth_exec::{BatchRun, Work};
use worth_query_decl::{Declares, Producer, WorthProducer};

use super::{Confined, Demanded, Error, Evidence, Inherited, PinnedCore, Reading};
use crate::memo::MemoStore;

/// The first refusal in demand order. Without a position the batch itself
/// stopped.
struct Refused<R> {
    at: Option<usize>,
    demanded: Demanded<R>,
}

impl<R> Refused<R> {
    fn at(at: usize, demanded: Demanded<R>) -> Self {
        Self {
            at: Some(at),
            demanded,
        }
    }
}

impl<R> From<worth_exec::Error> for Refused<R> {
    fn from(stop: worth_exec::Error) -> Self {
        let at = if let worth_exec::Error::WorkerPanicked { index } = stop {
            Some(index)
        } else {
            None
        };
        Self {
            at,
            demanded: stop.into(),
        }
    }
}

/// What the last run of one demand left its parent, and what it computed.
#[derive(Default)]
struct Slot {
    left: Mutex<Option<Evidence>>,
    run: BatchRun,
}

impl Evidence {
    /// Merges what the demands left, in demand order. A serial loop never
    /// reaches the ones after its refusal, and they leave nothing.
    fn gather<R>(
        &mut self,
        pinned: &super::Pinned,
        slots: impl Iterator<Item = Slot>,
        refused: Option<&Refused<R>>,
    ) {
        let reached = refused
            .and_then(|refused| refused.at)
            .map_or(usize::MAX, |at| at.saturating_add(1));
        for slot in slots.take(reached) {
            let left = slot.left.into_inner();
            if let Some(left) = left.unwrap_or_else(PoisonError::into_inner) {
                self.merge(pinned, left);
            }
        }
    }
}

impl PinnedCore {
    /// One demand of a batch, on whichever worker runs it.
    fn settle_reading<W: WorthProducer>(
        &self,
        work: &Work,
        inherited: Inherited,
        reading: Reading<'_>,
        slot: &Slot,
        produce: impl FnOnce(super::ConfinedCore<'_>) -> Result<W::Output, Demanded<W::Refusal>>,
    ) -> Result<W::Output, Demanded<W::Refusal>> {
        let inherited = Inherited {
            dues: inherited.dues.start(&slot.run),
            ..inherited
        };
        let (answer, mut left) = self.demand::<W>(work, inherited, reading, produce);
        // What the request stopped, no snapshot can answer again.
        left.incomplete |= work.require_running().is_err();
        slot.run.spent(work);
        *slot.left.lock().unwrap_or_else(PoisonError::into_inner) = Some(left);
        answer
    }
}

impl<P> Confined<'_, P> {
    /// Demand one child per item of `demands`, concurrently when `work` has
    /// workers to spare and in order on the caller's thread when it has
    /// none. The answers are in demand order.
    ///
    /// Everything the parent can observe is what calling
    /// [`Confined::produce`] on each item in turn gives: the first refusal in
    /// demand order wins, and the parent depends on exactly the demands up
    /// to it, whichever worker ran them. Each child is a full nested demand
    /// with its own `Confined`, disclosure and memo entry. Equal demands
    /// share one computation.
    ///
    /// `work` bounds the workers, the budget and the cancellation. Borrow it
    /// from the platform owner of the request, for example
    /// [`JobContext::work`](crate::JobContext::work). A child charges the
    /// `Work` it is handed, and may pass it on to demand its own children.
    /// One a memo answers charges nothing. An answer this request computed
    /// ahead of its turn, on a run whose charges were dropped, is computed
    /// and charged again when its turn comes. Once the request stops, the batch
    /// refuses with the stop. Neither a child whose `Work` refused a charge
    /// nor a parent that handles a stop is kept as reusable: another request
    /// may have the budget. A panicking child refuses with
    /// [`ExecutionStop::WorkerPanicked`](crate::ExecutionStop::WorkerPanicked).
    ///
    /// Children may run in any order and more than once, so `produce` must
    /// depend on nothing but its arguments. The parent's `Confined` cannot
    /// cross to another worker.
    #[inline]
    pub fn produce_ordered<'d, W, T>(
        &self,
        work: &Work,
        demands: &'d [T],
        reading: impl Fn(&'d T) -> Reading<'d>,
        produce: impl Fn(&Confined<'_, P>, &Work, &T) -> Result<W::Output, Demanded<W::Refusal>> + Sync,
    ) -> Result<Vec<W::Output>, Demanded<W::Refusal>>
    where
        W: WorthProducer<Output: Send>,
        T: Sync,
        P: Declares<Producer, W>,
    {
        self.inner
            .produce_ordered::<W, T>(work, demands, &reading, &|inner, item| {
                produce(&Confined::new(inner), inner.call.work, item)
            })
    }
}

type Evaluate<'a, T, O, R> =
    dyn Fn(super::ConfinedCore<'_>, &T) -> Result<O, Demanded<R>> + Sync + 'a;

impl super::ConfinedCore<'_> {
    fn produce_ordered<'d, W: WorthProducer<Output: Send>, T: Sync>(
        &self,
        work: &Work,
        demands: &'d [T],
        reading: &dyn Fn(&'d T) -> Reading<'d>,
        produce: &Evaluate<'_, T, W::Output, W::Refusal>,
    ) -> Result<Vec<W::Output>, Demanded<W::Refusal>> {
        let demand = || {
            // Read on the parent's thread, where an untracked read traps.
            let demands: Vec<_> = (demands.iter().enumerate())
                .map(|(at, item)| (at, reading(item), item, Slot::default()))
                .collect();
            let (root, inherited) = (self.root, self.call.descend());
            let forked = MemoStore::fork(&root.pinned.core.memo)?;
            if self.call.suspended.replace(true) {
                return Err(Error::CyclicProducerDependency.into());
            }
            let run = |work: &Work, (at, reading, item, slot): &(usize, Reading<'_>, &T, Slot)| {
                let _entered = forked.enter();
                root.settle_reading::<W>(work, inherited.clone(), *reading, slot, |confined| {
                    produce(confined, item)
                })
                .map_err(|demanded| Refused::at(*at, demanded))
            };
            let runs = demands.iter().map(|(.., slot)| slot.run.clone()).collect();
            let mut settle = inherited.dues.settling(runs);
            let answers = work.map_ordered_checked(&demands, run, |(.., slot)| settle(&slot.run));
            self.call.suspended.set(false);
            let slots = demands.into_iter().map(|(.., slot)| slot);
            (self.call.evidence.borrow_mut()).gather(
                &self.root.pinned,
                slots,
                answers.as_ref().err(),
            );
            answers.map_err(|refused| refused.demanded)
        };
        self.call.ended(demand())
    }
}
