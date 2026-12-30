//! The settlement's own work, lent to a producer beside its reads. Whatever
//! ends the evaluation first is what the settlement answers, even where the
//! producer handled it and answered.
use worth_exec::{ChargedBytes, Work};

use super::{DerivedReads, Fault, ProducerStop};

impl<'g> DerivedReads<'_, 'g> {
    /// Lends the work of the commit or preview settling this output, which
    /// its budget and cancellation bound, beside the reads. The first stop
    /// ends that settlement whatever `run` answers, and so does returning
    /// the stop of a scope nested in the work.
    pub fn with_work<T>(
        &mut self,
        run: impl FnOnce(&mut Self, &Work) -> Result<T, ProducerStop>,
    ) -> Result<T, ProducerStop> {
        self.enter_work()?;
        let work = self.work();
        let answer = run(self, work);
        self.leave_work(answer)
    }

    /// The work [`with_work`](Self::with_work) lends. A caller handing it out
    /// itself brackets it with `enter_work` and `leave_work`.
    pub fn work(&self) -> &'g Work {
        self.reads.work()
    }

    /// Refuses to lend work to an evaluation that already ended.
    pub fn enter_work(&mut self) -> Result<(), ProducerStop> {
        // An unreadable input came first. A stop met since must not end the
        // whole settlement ahead of it.
        if !self.latches.unreadable() {
            let running = self.reads.settle_work();
            running.map_err(|stop| self.fail(Fault::Stopped(stop)))?;
        }
        if self.latches.is_refused() {
            return Err(self.latched());
        }
        Ok(())
    }

    /// `answer`, unless the work or a read under it ended the evaluation.
    pub fn leave_work<T>(&mut self, answer: Result<T, ProducerStop>) -> Result<T, ProducerStop> {
        self.enter_work()?;
        answer.map_err(|stop| self.end_work(stop))
    }

    /// Refuses a read once the work met a stop, handled or not. It asks
    /// nothing new of the cancellation, so it costs and records nothing.
    pub fn admit_read(&mut self) -> Result<(), ProducerStop> {
        let stop = self.reads.work().first_stop();
        stop.map_or(Ok(()), |stop| Err(self.fail(Fault::Stopped(stop))))
    }

    /// One unit of the platform's own work for this evaluation.
    pub(crate) fn step(&mut self) -> Result<(), ProducerStop> {
        self.with_work(|_, work| Ok(work.charge(1, ChargedBytes::ZERO)?))
    }
}
