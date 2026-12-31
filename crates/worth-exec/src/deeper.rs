//! A descent carried on where one thread's stack could not hold it.

use std::thread;

use crate::work::Work;
use crate::Error;

impl Work {
    /// Runs `piece` on a new thread with `stack` bytes of its own, while this
    /// one waits for it. It spends, stops and unwinds as if it had been called
    /// here, and no other work runs meanwhile, so it is no way to run two
    /// things at once. For callbacks that ask one another to no fixed depth.
    ///
    /// Refuses with [`Error::StackUnavailable`] when the system grants no
    /// further thread.
    pub fn on_fresh_stack<R, E>(
        &self,
        stack: usize,
        piece: impl FnOnce(&Work) -> Result<R, E> + Send,
    ) -> Result<R, E>
    where
        R: Send,
        E: From<Error> + Send,
    {
        self.checkpoint()?;
        let (spawner, policy, allowance) = (self.spawner(), self.policy(), self.remaining());
        let continuation = self.lease().continuation();
        let ran = thread::scope(|scope| {
            let run = || continuation.carry(|| spawner.attempt(policy, allowance, piece));
            let worker = thread::Builder::new().stack_size(stack);
            worker.spawn_scoped(scope, run).ok()?.join().ok()
        });
        let Some(attempt) = ran else {
            return Err(Error::StackUnavailable.into());
        };
        // The piece observed its refusals on its own thread.
        if attempt.refused || attempt.stopped.is_some() {
            self.refusals().record(attempt.exceeded.or(attempt.stopped));
        }
        self.events.append(attempt.cost.as_ref());
        self.adopt(attempt, &mut 0, None)
    }
}
