use super::{
    needs_backoff, overdue, report_failure, signal, tick_of, Arc, Batch, Command, Completion,
    Error, HomeTask, HomeWork, Input, IssuedWork, NodeId, Ordering, WorkDue, MAIN,
};

impl<P: worth_query_decl::WorthProgram> HomeWork<P> {
    pub(super) fn peek(&self, node: NodeId) -> Result<Input, Error> {
        Ok(self
            .graph
            .peek(node)
            .map_err(signal)?
            .copied()
            .unwrap_or_default())
    }

    pub(super) fn sample(&self, batch: &mut Batch<u64, Input>, enabled: bool) -> Result<(), Error> {
        let [(_, timers), (_, provider), (_, maint)] = &self.lanes;
        let due: WorkDue = self
            .core()
            .rel
            .work_due(MAIN, enabled && !provider.issued)?;
        let now = due.now;
        batch.advance_clock(now);
        batch.set(self.lease.input, (due.lease, 0));
        let exp = (!maint.issued)
            .then(|| self.core().rel.next_record_expiry())
            .transpose()?
            .flatten()
            .map(tick_of);
        for (lane, at) in [(timers, due.schedules), (provider, due.effects)] {
            if !lane.issued {
                let prior = self.peek(lane.input)?;
                batch.set(lane.input, (at.map(|t| overdue(t, now, prior.0)), prior.1));
            }
        }
        if let Some(t) = exp.filter(|t| !self.continuing || *t > now) {
            let prior = self.peek(maint.input)?;
            if prior.0.is_none_or(|old| t < old) {
                batch.set(maint.input, (Some(overdue(t, now, prior.0)), prior.1));
            }
        }
        Ok(())
    }

    pub(super) fn issue(&mut self) -> Result<Vec<IssuedWork>, Error> {
        let settled = self.graph.settle().map_err(signal)?;
        self.refresh = settled.changed().contains(&self.lease.ready)
            && self.peek(self.lease.input)?.0.is_some();
        let mut jobs = Vec::new();
        for cmd in settled.commands() {
            let Command::Start { node, token, .. } = cmd else {
                return Err(Error::live_closed());
            };
            let (task, lane) = self
                .lanes
                .iter_mut()
                .find(|(_, l)| l.request == *node)
                .ok_or_else(Error::live_closed)?;
            lane.issued = true;
            jobs.push(IssuedWork {
                task: *task,
                token: token.clone(),
                more: (*task == HomeTask::Maintenance).then(Arc::default),
            });
        }
        Ok(jobs)
    }

    /// Schedule failures and contention use the graph's fixed backoff.
    pub fn complete(
        &mut self,
        job: IssuedWork,
        result: Result<(), Error>,
        on_error: &dyn Fn(&Error),
    ) -> Result<(), Error> {
        let Err(error) = result else {
            return self.finish(job, false);
        };
        if error.is_fatal() {
            return report_failure(error, on_error);
        }
        let settled = self.finish(job, needs_backoff(&error));
        report_failure(error, on_error)?;
        settled
    }

    pub(super) fn finish(&mut self, job: IssuedWork, backoff: bool) -> Result<(), Error> {
        let now = tick_of(self.core().now()?);
        let next_maint = if !backoff && job.task == HomeTask::Maintenance {
            let (continuation, cadence) = {
                let policy = self.core().engine_config().maintenance_policy();
                (policy.continuation, policy.cadence)
            };
            self.continuing = job.more.is_some_and(|more| more.load(Ordering::Acquire));
            let delay = if self.continuing {
                continuation.min(cadence)
            } else {
                cadence
            };
            let base = now.after(delay);
            match self.core().rel.next_record_expiry()?.map(tick_of) {
                Some(t) if t <= now && self.continuing => base,
                Some(t) if t <= now => Some(now),
                Some(t) => Some(base.map_or(t, |b| b.min(t))),
                None => base,
            }
        } else {
            None
        };
        let commits = self.graph.commits() + 1;
        let mut batch = Batch::new();
        batch.advance_clock(now);
        let (_, lane) = self
            .lanes
            .iter_mut()
            .find(|(t, _)| *t == job.task)
            .ok_or_else(Error::live_closed)?;
        let outcome = if backoff {
            Completion::Failed
        } else {
            batch.set(lane.input, (next_maint, commits));
            Completion::Succeeded((None, 0))
        };
        batch.complete(lane.request, job.token, outcome);
        lane.issued = false;
        self.commit(batch)?;
        self.refresh = true;
        Ok(())
    }
}
