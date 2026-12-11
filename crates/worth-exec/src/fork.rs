//! Fork-join: two pieces, the right one speculative on a leased helper.

use std::num::NonZeroUsize;
use std::thread;

use crate::budget::ExecutionRequestPolicy;
use crate::speculate::joined;
use crate::work::{Attempt, Work};
use crate::Error;

impl Work {
    /// Runs `left`, then `right`, each under a child of this work, and returns
    /// both results; they add their work and their longer span. Under a
    /// parallel policy `right` starts at once on a helper from the request's
    /// lease, or runs inline after `left` when none is spare.
    pub fn fork_join<A, B, E, FA, FB>(&self, left: FA, right: FB) -> Result<(A, B), E>
    where
        A: Send,
        B: Send,
        E: From<Error> + Send,
        FA: Fn(&Work) -> Result<A, E> + Sync,
        FB: Fn(&Work) -> Result<B, E> + Sync,
    {
        self.checkpoint()?;
        let (left_attempt, speculated) = self.start_fork(&left, &right);
        let (left, left_spent) = self.adopt(left_attempt);
        let checked = left.and_then(|left| self.checkpoint().map(|()| left).map_err(E::from));
        let left = match checked {
            Ok(left) => left,
            Err(error) => {
                self.absorb(left_spent);
                return Err(error);
            }
        };
        let allowance = self.remaining().after(left_spent);
        let right_attempt = match speculated {
            Some(attempt) if attempt.holds_under(allowance) => attempt,
            _ => self
                .spawner()
                .attempt(halves(self.policy()).1, allowance, |work| right(work)),
        };
        let (right, right_spent) = self.adopt(right_attempt);
        self.absorb(left_spent.alongside(right_spent));
        Ok((left, right?))
    }

    /// Runs `left` under everything this work may still spend, with `right`
    /// speculating beside it when the lease spares a helper.
    fn start_fork<A, B, E, FA, FB>(
        &self,
        left: &FA,
        right: &FB,
    ) -> (Attempt<A, E>, Option<Attempt<B, E>>)
    where
        A: Send,
        B: Send,
        E: Send,
        FA: Fn(&Work) -> Result<A, E> + Sync,
        FB: Fn(&Work) -> Result<B, E> + Sync,
    {
        let (allowance, spawner) = (self.remaining(), self.spawner());
        let (left_policy, right_policy) = halves(self.policy());
        let helper = self
            .lease()
            .take(usize::from(self.policy().max_workers().get() > 1));
        if helper.count() == 0 {
            return (
                spawner.attempt(left_policy, allowance, |work| left(work)),
                None,
            );
        }
        thread::scope(|scope| {
            let right =
                scope.spawn(|| spawner.attempt(right_policy, allowance, |work| right(work)));
            let left = spawner.attempt(left_policy, allowance, |work| left(work));
            (left, Some(joined(right)))
        })
    }
}

/// The request's workers divided between the two sides of a fork, so each
/// side reports the share of the request it may use. A side left with one
/// worker runs serially.
fn halves(policy: ExecutionRequestPolicy) -> (ExecutionRequestPolicy, ExecutionRequestPolicy) {
    let workers = policy.max_workers().get();
    let of = |share: usize| match NonZeroUsize::new(share) {
        Some(share) if share.get() > 1 => ExecutionRequestPolicy::Automatic(share),
        _ => ExecutionRequestPolicy::Serial,
    };
    (of(workers - workers / 2), of(workers / 2))
}
