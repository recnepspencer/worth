//! The settlement's own work, lent to a producer beside its reads. Whatever
//! ends the evaluation first is what the settlement answers, even where the
//! producer handled it and answered.
use worth_exec::{ChargedBytes, Work};

use super::{DerivedReads, Fault, ProducerFailure, Unproduced};
use crate::schema::ProducerDefect;

/// Why a producer's reads or work could not finish: a stop of the request, a
/// wait or an input that could not be read. Pass it on with `?`. It names no
/// cause to the producer, which can only end with it.
#[derive(Debug)]
pub struct ProducerStop(Unproduced);

impl From<worth_exec::Error> for ProducerStop {
    fn from(stop: worth_exec::Error) -> Self {
        Self(Unproduced(Fault::Stopped(stop)))
    }
}

impl From<Unproduced> for ProducerStop {
    fn from(unread: Unproduced) -> Self {
        Self(unread)
    }
}

impl From<ProducerStop> for Unproduced {
    fn from(stop: ProducerStop) -> Self {
        stop.0
    }
}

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
        if let Some(failure) = &self.failure {
            return Err(held(failure));
        }
        let running = self.reads.settle_work();
        running.map_err(|stop| self.stop(stop).into())
    }

    /// `answer`, unless the work or a read under it ended the evaluation.
    pub fn leave_work<T>(&mut self, answer: Result<T, ProducerStop>) -> Result<T, ProducerStop> {
        self.enter_work()?;
        if let Err(ProducerStop(Unproduced(Fault::Stopped(stop)))) = answer {
            return Err(self.stop(stop).into());
        }
        answer
    }

    /// Refuses a read once the work met a stop, handled or not. It asks
    /// nothing new of the cancellation, so it costs and records nothing.
    pub fn admit_read(&mut self) -> Result<(), Unproduced> {
        let stop = self.reads.work().first_stop();
        stop.map_or(Ok(()), |stop| Err(self.stop(stop)))
    }

    /// One unit of the platform's own work for this evaluation.
    pub(crate) fn step(&mut self) -> Result<(), Unproduced> {
        self.with_work(|_, work| Ok(work.charge(1, ChargedBytes::ZERO)?))?;
        Ok(())
    }

    pub(super) fn stop(&mut self, stop: worth_exec::Error) -> Unproduced {
        self.latch(stop.into());
        Unproduced(Fault::Stopped(stop))
    }

    pub(super) fn defect(&mut self, defect: ProducerDefect) -> Unproduced {
        self.latch(ProducerFailure::Defect(defect));
        Unproduced::refused("a producer input broke its contract")
    }

    /// Keeps the first failure. A stop the work already met came before
    /// `failure`, even if the producer handled it.
    pub(super) fn latch(&mut self, failure: ProducerFailure) {
        if self.failure.is_some() {
            return;
        }
        let first = (self.reads.work().first_stop()).map_or(failure, ProducerFailure::Stopped);
        if let ProducerFailure::Stopped(stop) = first {
            self.reads.stop(stop);
        }
        self.failure = Some(first);
    }
}

/// What an evaluation that ended with `failure` answers from then on.
fn held(failure: &ProducerFailure) -> ProducerStop {
    if let ProducerFailure::Stopped(stop) = failure {
        return (*stop).into();
    }
    Unproduced::refused("this evaluation already ended").into()
}
