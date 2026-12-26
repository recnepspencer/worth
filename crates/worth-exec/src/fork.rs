//! Fork-join: two pieces, the right one speculative on a leased helper.

use std::num::NonZeroUsize;

use crate::budget::ExecutionRequestPolicy;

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
        let mut longest = 0;
        let left = self.adopt(left_attempt, &mut longest, None)?;
        self.checkpoint()?;
        let allowance = self.remaining();
        let right_attempt = match speculated {
            Some(attempt) if attempt.holds_under(allowance) => attempt,
            _ => self
                .spawner()
                .attempt(halves(self.policy()).1, allowance, right),
        };
        Ok((left, self.adopt(right_attempt, &mut longest, None)?))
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
        let Some(helper) = self
            .lease()
            .take(usize::from(self.policy().max_workers().get() > 1))
        else {
            return (spawner.attempt(left_policy, allowance, left), None);
        };
        let mut speculative = None;
        let first = helper.scope(|scope| {
            scope.execute(|| {
                let attempt = || spawner.attempt(right_policy, allowance, right);
                speculative = Some(helper.handoff.help(attempt));
            });
            spawner.attempt(left_policy, allowance, left)
        });
        (first, speculative)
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
