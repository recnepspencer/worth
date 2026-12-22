//! Independent nested demands on the workers of the caller's [`Work`],
//! answered and recorded exactly as a serial loop over them would be.
use std::sync::{Mutex, PoisonError};

use worth_exec::{Work, WorkLedger};
use worth_query_decl::{Declares, Producer, WorthProducer};

use super::{Confined, Error, Evidence, Inherited, PinnedSnapshot, Reading};
use crate::memo::MemoStore;

/// The first refusal in demand order. Without a position the batch itself
/// stopped: it was cancelled, ran out of budget or a producer panicked.
struct Refused {
    at: Option<usize>,
    error: Error,
}

impl From<worth_exec::Error> for Refused {
    fn from(stop: worth_exec::Error) -> Self {
        Self {
            at: None,
            error: stop.into(),
        }
    }
}

/// A callback that carried on past its stop has no answer to keep.
fn unstopped(work: &Work) -> Result<(), Error> {
    work.checkpoint()?;
    work.exceeded().map_or(Ok(()), |stop| Err(stop.into()))
}

/// What the last run of one demand left: its evidence, and what computing
/// it charged.
#[derive(Default)]
struct Slot(Mutex<Option<(Evidence, WorkLedger)>>);

impl Slot {
    /// Keeps what a run left in place of an earlier one's. A demand run
    /// again under a tighter allowance may find the answer its first run
    /// left in the memo: it owes what that run charged.
    fn settle(&self, work: &Work, computed: bool, mut left: Evidence) -> Result<(), Error> {
        let mut slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let owed = match slot.take() {
            Some((_, spent)) if !computed => work.charge(spent.work_units(), spent.charged_bytes()),
            _ => Ok(()),
        };
        // What the request stopped, no snapshot can answer again.
        left.incomplete |= unstopped(work).is_err();
        *slot = Some((left, work.ledger()));
        Ok(owed?)
    }
}

impl Evidence {
    /// Merges what the demands left, in demand order. A serial loop never
    /// reaches the ones after its refusal.
    fn gather(&mut self, slots: Vec<Slot>, refused: Option<&Refused>) {
        let reached = refused
            .and_then(|refused| refused.at)
            .map_or(slots.len(), |at| at.saturating_add(1));
        self.incomplete |= refused.is_some_and(|refused| refused.at.is_none());
        for Slot(slot) in slots.into_iter().take(reached) {
            if let Some((left, _)) = slot.into_inner().unwrap_or_else(PoisonError::into_inner) {
                self.merge(left);
            }
        }
    }
}

impl<P> PinnedSnapshot<P> {
    /// One demand of a batch, on whichever worker runs it.
    fn settled<W: WorthProducer>(
        &self,
        work: &Work,
        inherited: Inherited,
        reading: Reading<'_>,
        slot: &Slot,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, Error>,
    ) -> Result<W::Output, Error>
    where
        P: Declares<Producer, W>,
    {
        let mut computed = false;
        let (answer, left) = self.demand::<W, Error>(inherited, false, reading, |confined| {
            computed = true;
            let output = produce(confined)?;
            unstopped(work)?;
            Ok(output)
        });
        let owed = slot.settle(work, computed, left);
        let output = answer?;
        owed.map(|()| output)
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
    /// One a memo answers charges nothing. Once the request stops, the batch
    /// refuses with the stop and neither the interrupted children nor a
    /// parent that handles the refusal are kept as reusable. A panicking
    /// child refuses with
    /// [`ExecutionStop::WorkerPanicked`](crate::ExecutionStop::WorkerPanicked).
    ///
    /// Children may run in any order and more than once, so `produce` must
    /// depend on nothing but its arguments. The parent's `Confined` cannot
    /// cross to another worker.
    pub fn produce_ordered<'d, W, T>(
        &self,
        work: &Work,
        demands: &'d [T],
        reading: impl Fn(&'d T) -> Reading<'d>,
        produce: impl Fn(&Confined<'_, P>, &Work, &T) -> Result<W::Output, Error> + Sync,
    ) -> Result<Vec<W::Output>, Error>
    where
        W: WorthProducer<Output: Send>,
        T: Sync,
        P: Declares<Producer, W>,
    {
        self.call.read(|| {
            // Read on the parent's thread, where an untracked read traps.
            let demands: Vec<_> = (demands.iter().enumerate())
                .map(|(at, item)| (at, reading(item), item, Slot::default()))
                .collect();
            let (root, inherited) = (self.root, self.call.descend());
            let forked = MemoStore::fork(&root.pinned.core.memo)?;
            if self.call.suspended.replace(true) {
                return Err(Error::CyclicProducerDependency);
            }
            let answers = work.map_ordered(&demands, |work, (at, reading, item, slot)| {
                let _joined = forked.enter();
                root.settled::<W>(work, inherited.clone(), *reading, slot, |confined| {
                    produce(confined, work, item)
                })
                .map_err(|error| Refused {
                    at: Some(*at),
                    error,
                })
            });
            self.call.suspended.set(false);
            let slots = demands.into_iter().map(|(.., slot)| slot).collect();
            (self.call.evidence.borrow_mut()).gather(slots, answers.as_ref().err());
            answers.map_err(|refused| refused.error)
        })
    }
}
