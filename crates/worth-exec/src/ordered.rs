//! Ordered map and reduce: speculative in parallel, settled serially.

use crate::kernel::{can_speculate_at, Batch};
use crate::speculate::speculate;
use crate::work::{Event, Work};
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
    /// An evaluator that unwinds returns [`Error::WorkerPanicked`] at its index.
    /// Under a parallel policy the calling thread runs items too, with as
    /// many helpers as the request's workers have spare. An item may nest
    /// operations of its own. Nested maps share idle helpers with their
    /// siblings and keep making progress locally when the team is full.
    pub fn map_ordered<T, R, E, F>(&self, items: &[T], map: F) -> Result<Vec<R>, E>
    where
        T: Sync,
        R: Send,
        E: From<Error> + Send,
        F: Fn(&Work, &T) -> Result<R, E> + Sync,
    {
        self.ordered_batch(
            Some(Batch::Plain),
            items,
            &mut (),
            |work, (), item| map(work, item),
            |_, _, _, _| false,
            |(), value| Ok(value),
        )
    }

    /// [`map_ordered`](Self::map_ordered) for items whose runs can see what
    /// the others left, for instance in a cache they share. An item that ran
    /// ahead may then have read, or left undone, what a serial run would not.
    ///
    /// Once every run ahead has ended, and the items before it have settled,
    /// `stands` answers whether an item's run may count. It is asked in item
    /// order, only about runs the budget admits, starting at item zero.
    /// If the first item runs inline, the entire map stays inline and
    /// `stands` is never called. `true` settles the run. After `false` the
    /// item runs again, alone, and its earlier charges are dropped. `stands`
    /// cannot capture the parent work: `Work` is not `Sync`.
    pub fn map_ordered_checked<T, R, E, F>(
        &self,
        items: &[T],
        map: F,
        mut stands: impl FnMut(&T) -> bool + Send,
    ) -> Result<Vec<R>, E>
    where
        T: Sync,
        R: Send,
        E: From<Error> + Send,
        F: Fn(&Work, &T) -> Result<R, E> + Sync,
    {
        self.ordered_batch(
            Some(Batch::Checked),
            items,
            &mut (),
            |work, (), item| map(work, item),
            |_, item, _, _| !stands(item),
            |(), value| Ok(value),
        )
    }

    /// A checked map that has used its speculation depth. Keep the same
    /// child allowances, cancellation boundaries, cost recording and span.
    pub(crate) fn inline<T, R, E>(
        &self,
        items: &[T],
        map: impl Fn(&Work, &T) -> Result<R, E> + Sync,
    ) -> Result<Vec<R>, E>
    where
        T: Sync,
        R: Send,
        E: From<Error> + Send,
    {
        self.ordered_batch(
            None,
            items,
            &mut (),
            |work, (), item| map(work, item),
            |_, _, _, _| false,
            |(), value| Ok(value),
        )
    }

    /// Stages proposals in input order on an isolated clone of `base`.
    /// Each wave is the longest contiguous prefix ready on its base.
    /// Speculation starts only before the first item of each wave, so all
    /// speculative reads precede the first staged write in that wave.
    /// If the first item is not ready for speculation, it runs alone on the
    /// current state, where the evaluator can report a missing prerequisite.
    ///
    /// Evaluation must be deterministic and side-effect free apart from
    /// charges on the supplied child. It returns a proposal and its observed
    /// dependencies, including absence. Returning false from `conflicts`
    /// guarantees the same proposal, observations and charges after the
    /// preceding staged writes in this wave. Report conflicts conservatively.
    /// A speculative error after the first item is always re-evaluated.
    ///
    /// `apply` receives the accepted proposal and observations, even for a
    /// no-op. Return the actual write footprint, including any extra writes.
    /// An error stops settlement and drops the entire candidate. Keep changes
    /// isolated from `base` and defer external effects. To retain reads behind
    /// a caught refusal, carry it as a proposal with observations and record
    /// the accepted reads in the enclosing attempt before returning the error.
    ///
    /// Only the serial prefix counts, including the first failing evaluation.
    /// Each piece settles before `apply` and before checking for cancellation
    /// at the next index. An evaluator panic is an indexed
    /// [`Error::WorkerPanicked`] and retains its accepted charges. As with
    /// [`map_ordered`](Self::map_ordered), a wave adds its longest span.
    ///
    /// A child is shared. Its evaluator cannot replace it to erase charges
    /// or discard the request's cancellation token and worker lease.
    /// ```compile_fail,E0594
    /// use worth_exec::{issue_root_work, unbounded_budget, uncancellable_token, Error, ExecutionRequestPolicy};
    /// let fresh = || issue_root_work(ExecutionRequestPolicy::Serial, unbounded_budget(), uncancellable_token());
    /// let _answer = fresh().speculate_ordered_waves(&(), &[()], |_, _| true, |child, _, _| {
    ///     *child = fresh();
    ///     Ok::<_, Error>(((), ()))
    /// }, |_, _| false, |_, _, _| Ok(()));
    /// ```
    ///
    /// The conflict check is a pure predicate used only for speculative
    /// reuse. Its `Sync` bound prevents capturing the parent work to spend
    /// from the balance used to validate the candidate.
    /// ```compile_fail,E0277
    /// use worth_exec::{issue_root_work, unbounded_budget, uncancellable_token, ChargedBytes, Error, ExecutionRequestPolicy};
    /// let work = issue_root_work(ExecutionRequestPolicy::Serial, unbounded_budget(), uncancellable_token());
    /// let _answer = work.speculate_ordered_waves(&(), &[(), ()], |_, _| true,
    ///     |_, _, _| Ok::<_, Error>(((), ())),
    ///     |_, _| work.charge(1, ChargedBytes::ZERO).is_err(), |_, _, _| Ok(()));
    /// ```
    pub fn speculate_ordered_waves<S, T, D, R, W, E>(
        &self,
        base: &S,
        items: &[T],
        is_ready: impl Fn(&S, &T) -> bool,
        evaluate: impl Fn(&Work, &S, &T) -> Result<(D, R), E> + Sync,
        conflicts: impl Fn(&[W], &R) -> bool + Sync,
        mut apply: impl FnMut(&mut S, D, R) -> Result<W, E>,
    ) -> Result<S, E>
    where
        S: Clone + Sync,
        T: Sync,
        D: Send,
        R: Send,
        E: From<Error> + Send,
    {
        self.checkpoint()?;
        let (mut state, mut pending) = (base.clone(), items);
        while !pending.is_empty() {
            let ready = pending.iter().take_while(|i| is_ready(&state, i)).count();
            let (wave, rest) = pending.split_at(ready.max(1));
            self.ordered_batch(
                Some(Batch::Wave {
                    offset: items.len() - pending.len(),
                }),
                wave,
                &mut state,
                &evaluate,
                // The first item ran on this exact base.
                |index, _, settled, result| {
                    index != 0
                        && !matches!(result, Some(Ok((_, reads))) if !conflicts(settled, reads))
                },
                |state, (proposal, reads)| apply(state, proposal, reads),
            )?;
            self.checkpoint()?;
            pending = rest;
        }
        Ok(state)
    }

    /// Only evaluation sees the shared base. Once all workers have joined,
    /// settlement can borrow it exclusively and validate against the actual
    /// prefix (including replacement footprints from retries).
    fn ordered_batch<S, T, R, A, E>(
        &self,
        batch: Option<Batch>,
        items: &[T],
        state: &mut S,
        evaluate: impl Fn(&Work, &S, &T) -> Result<R, E> + Sync,
        mut conflicts: impl FnMut(usize, &T, &[A], Option<&Result<R, E>>) -> bool,
        mut apply: impl FnMut(&mut S, R) -> Result<A, E>,
    ) -> Result<Vec<A>, E>
    where
        S: Sync,
        T: Sync,
        R: Send,
        E: From<Error> + Send,
    {
        let offset = match batch {
            None | Some(Batch::Plain | Batch::Checked) => 0,
            Some(Batch::Wave { offset }) => offset,
        };
        let _caller = if !self.in_ordered_batch && !items.is_empty() {
            self.enter_batch()
        } else {
            None
        };
        if !items.is_empty() {
            self.checkpoint()?;
        }
        let _level = self.events.open(Event::Ordered);
        let workers = self.policy().max_workers().get().min(items.len());
        let mut ahead = None;
        let spawner = self.spawner().ordered_child();
        let mut settled = Vec::with_capacity(items.len());
        let mut longest = 0;
        for (index, item) in items.iter().enumerate() {
            // Sample cancellation only at a serial boundary, never between
            // evaluation and adoption.
            if index != 0 {
                self.checkpoint()?;
            }
            // Checked maps settle debts from item zero. Waves register
            // conflicts before staging any writes. Only plain maps can
            // recruit a finished sibling after an inline prefix.
            let first = ahead.is_none();
            if workers > 1
                && first
                && batch.is_some_and(|kind| can_speculate_at(kind, index))
                && let Some(pending) = items.get(index..)
                && let Some(helpers) = self.lease().take(workers.min(pending.len()) - 1)
            {
                let attempts = speculate(
                    pending,
                    &|work, item| evaluate(work, state, item),
                    helpers,
                    self.remaining(),
                    &spawner,
                    self.policy(),
                );
                ahead = Some(attempts.into_iter());
            }
            let attempt = ahead
                .as_mut()
                .and_then(Iterator::next)
                .flatten()
                .filter(|a| {
                    // The first attempt started on this exact allowance,
                    // even when earlier items ran inline. Its refusal holds.
                    (first || a.holds_under(self.remaining()))
                        && !conflicts(index, item, &settled, a.result.as_ref().ok())
                })
                .unwrap_or_else(|| {
                    spawner.attempt(self.policy(), self.remaining(), |work| {
                        evaluate(work, state, item)
                    })
                });
            self.events.child(attempt.cost.as_ref());
            let result = self.adopt(attempt, &mut longest, Some(offset + index))?;
            let staged = apply(state, result);
            // Honor stops observed by staging without sampling a new one.
            self.check_stop()?;
            settled.push(staged?);
        }
        Ok(settled)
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
