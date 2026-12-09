//! Ordered map and reduce: speculative in parallel, settled serially.

use crate::allowance::Allowance;
use crate::ledger::WorkLedger;
use crate::speculate::speculate;
use crate::work::{Attempt, Work};
use crate::Error;

impl Work {
    /// Applies `map` to every item and returns the results in item order.
    ///
    /// Each item runs under a child of this work. The least-indexed item
    /// that fails decides the error, and every ceiling is checked against the
    /// canonical prefix sum: item `i` may spend only what the items before it
    /// left, so the ledger holds exactly the charges of the items a serial
    /// run would have run. The items add their work and their longest span.
    ///
    /// Under a parallel policy the calling thread runs items too, with as
    /// many helpers as the request's workers have spare. An item may nest
    /// operations of its own: they draw helpers from the same lease and run
    /// inline on their thread when none are spare, so nesting never runs
    /// more threads than the policy allows and never waits for a worker.
    pub fn map_ordered<T, R, E, F>(&self, items: &[T], map: F) -> Result<Vec<R>, E>
    where
        T: Sync,
        R: Send,
        E: From<Error> + Send,
        F: Fn(&Work, &T) -> Result<R, E> + Sync,
    {
        let mut speculated = self.speculate_map(items, &map);
        let (spawner, policy) = (self.spawner(), self.policy());
        let (mut results, mut failure) = (Vec::with_capacity(items.len()), None);
        self.settle_in_order(items, &mut |index, item, allowance| {
            let attempt = match speculated.get_mut(index).and_then(Option::take) {
                Some(attempt) if attempt.holds_under(allowance) => attempt,
                _ => spawner.attempt(policy, allowance, |work| map(work, item)),
            };
            let (result, spent) = self.adopt(attempt);
            match result {
                Ok(result) => results.push(result),
                Err(error) => failure = Some(error),
            }
            (spent, failure.is_none())
        })?;
        failure.map_or(Ok(results), Err)
    }

    /// Speculative attempts of `items` on the helpers the lease can spare
    /// now, or none when the policy is serial or no helper is spare.
    fn speculate_map<T, R, E, F>(&self, items: &[T], map: &F) -> Vec<Option<Attempt<R, E>>>
    where
        T: Sync,
        R: Send,
        E: Send,
        F: Fn(&Work, &T) -> Result<R, E> + Sync,
    {
        let workers = self.policy().max_workers().get().min(items.len());
        let helpers = self.lease().take(workers.saturating_sub(1));
        if helpers.count() == 0 {
            return Vec::new();
        }
        let (allowance, spawner) = (self.remaining(), self.spawner());
        speculate(
            items,
            map,
            helpers.count(),
            allowance,
            &spawner,
            self.policy(),
        )
    }

    /// Settles one piece per item in order, each under what the earlier ones
    /// left, until one reports failure or the request is stopped; the ledger
    /// then holds exactly what the settled pieces spent, side by side.
    /// `piece` answers what it spent and whether to go on.
    fn settle_in_order<T>(
        &self,
        items: &[T],
        piece: &mut dyn FnMut(usize, &T, Allowance) -> (WorkLedger, bool),
    ) -> Result<(), Error> {
        let (mut spent, mut taken) = (WorkLedger::default(), WorkLedger::default());
        for (index, item) in items.iter().enumerate() {
            if let Err(stopped) = self.checkpoint() {
                self.absorb(spent);
                return Err(stopped);
            }
            let (cost, go_on) = piece(index, item, self.remaining().after(taken));
            spent = spent.alongside(cost);
            taken = taken.then(cost);
            if !go_on {
                break;
            }
        }
        self.absorb(spent);
        Ok(())
    }

    /// Combines the items pairwise, level by level, in a tree whose shape
    /// depends only on how many items there are. Each level is one
    /// [`map_ordered`](Self::map_ordered), so the least-indexed failing pair
    /// of the first failing level decides the error, and the span grows by
    /// one level's longest combine per level.
    pub fn reduce<R, E, F>(&self, items: Vec<R>, combine: F) -> Result<Option<R>, E>
    where
        R: Send + Sync,
        E: From<Error> + Send,
        F: Fn(&Work, &R, &R) -> Result<R, E> + Sync,
    {
        let mut level = items;
        while level.len() > 1 {
            let (pairs, _odd) = level.as_chunks::<2>();
            let mut next = self.map_ordered(pairs, |work, [earlier, later]| {
                combine(work, earlier, later)
            })?;
            if level.len() % 2 == 1 {
                next.extend(level.pop());
            }
            level = next;
        }
        Ok(level.pop())
    }
}
