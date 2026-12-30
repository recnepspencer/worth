//! A synchronous adapter for HomeWork. The condition variable only
//! interrupts a wait. All decisions about what is owed stay in HomeWork.
use super::{Error, Home, HomeWork, ScheduleRegistry};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use worth_exec::BackgroundWorker;
use worth_home::{tick_of, timestamp_of, EffectDriver};
use worth_signal::Tick;
use worth_value::Timestamp;

#[derive(Default)]
struct Flags {
    notified: bool,
    stop: bool,
}

#[derive(Default)]
struct Interrupt {
    flags: Mutex<Flags>,
    ready: Condvar,
}

impl Interrupt {
    fn signal(&self, stop: bool) {
        let mut flags = self.flags.lock().unwrap_or_else(|p| p.into_inner());
        flags.notified = true;
        flags.stop |= stop;
        self.ready.notify_one();
    }

    // Consume the wake before sampling. Even a publication between the
    // sample and entering the wait will therefore interrupt that wait.
    fn begin(&self) -> Result<bool, Error> {
        let mut flags = self.flags.lock()?;
        flags.notified = false;
        Ok(!flags.stop)
    }

    fn wait(&self, timeout: Option<Duration>) -> Result<(), Error> {
        let flags = self.flags.lock()?;
        if !flags.notified {
            match timeout {
                Some(delay) => drop(self.ready.wait_timeout(flags, delay)?),
                None => drop(self.ready.wait(flags)?),
            }
        }
        Ok(())
    }
}

/// Drive a Home from an event loop or a manual clock. No thread is owned.
pub struct HomeWorker<'a, P> {
    work: HomeWork<P>,
    driver: Option<Arc<dyn EffectDriver + 'a>>,
    on_error: Arc<dyn Fn(&Error) + Send + Sync>,
    interrupt: Arc<Interrupt>,
    // The registered callbacks are weak. This is their sole owner.
    _schedules: Arc<ScheduleRegistry>,
}

impl<'a, P: worth_query_decl::WorthProgram> HomeWorker<'a, P> {
    pub(crate) fn new(
        home: Home<P>,
        schedules: ScheduleRegistry,
        driver: Option<Arc<dyn EffectDriver + 'a>>,
        on_error: Arc<dyn Fn(&Error) + Send + Sync>,
    ) -> Result<Self, Error> {
        let interrupt = Arc::new(Interrupt::default());
        let wake = interrupt.clone();
        let work = home.home_work(move || wake.signal(false))?;
        let schedules = Arc::new(schedules);
        if !schedules.handlers.is_empty() {
            schedules.admit()?;
            let mut owner = home.core.worker_schedules.lock()?;
            if owner.upgrade().is_some()
                || schedules
                    .handlers
                    .keys()
                    .any(|id| home.schedules.handlers.contains_key(id))
            {
                return Err(Error::unsupported(
                    "schedule",
                    "schedule handler already registered",
                ));
            }
            *owner = Arc::downgrade(&schedules);
        }
        Ok(Self {
            work,
            driver,
            on_error,
            interrupt,
            _schedules: schedules,
        })
    }

    /// Run one bounded turn and return the number of graph starts serviced.
    pub fn step(&mut self) -> Result<usize, Error> {
        if !self.interrupt.begin()? {
            return Ok(0);
        }
        self.turn()
    }

    fn turn(&mut self) -> Result<usize, Error> {
        let jobs = self.work.advance(self.driver.clone(), &*self.on_error)?;
        let mut count = 0;
        for (job, operation) in jobs {
            if self.interrupt.flags.lock()?.stop {
                break;
            }
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(operation))
                .unwrap_or_else(|_| Err(worth_exec::Error::WorkerPanicked { index: 0 }.into()));
            self.work.complete(job, result, &*self.on_error)?;
            count += 1;
        }
        Ok(count)
    }

    /// A commit or explicit wake requests an immediate turn.
    pub fn next_wake(&self) -> Option<Tick> {
        if self
            .interrupt
            .flags
            .lock()
            .is_ok_and(|flags| flags.notified)
        {
            Some(Tick::ZERO)
        } else {
            self.work.next_wake()
        }
    }

    /// [`next_wake`](Self::next_wake) on the home clock.
    pub fn wake_deadline(&self) -> Option<Timestamp> {
        self.next_wake().map(timestamp_of)
    }

    /// How long until [`next_wake`](Self::next_wake) at `now`, in tick space.
    pub fn wake_in(&self, now: Timestamp) -> Option<Duration> {
        let at = self.next_wake()?.ceiling().map_or(u64::MAX, Tick::get);
        Some(Duration::from_micros(at.saturating_sub(tick_of(now).get())))
    }

    /// Advance until the graph has no more work due at the current time.
    /// Use step instead when producers may continuously enqueue work.
    pub fn drain_due(&mut self) -> Result<usize, Error> {
        let mut count = 0;
        loop {
            count += self.step()?;
            let now = self.work.home.clock()?;
            if self.wake_in(now).is_none_or(|wait| !wait.is_zero()) {
                return Ok(count);
            }
        }
    }

    /// Request an immediate turn after advancing a manual clock.
    pub fn wake(&self) {
        self.interrupt.signal(false);
    }
}

impl<P: worth_query_decl::WorthProgram> HomeWorker<'static, P> {
    pub(crate) fn start(mut self) -> Result<RunningHomeWorker, Error> {
        let interrupt = self.interrupt.clone();
        let stop = interrupt.clone();
        let thread = BackgroundWorker::spawn(
            "worth-home",
            move || {
                let result = self.run();
                if let Err(error) = &result {
                    (self.on_error)(error);
                }
                result
            },
            move || stop.signal(true),
        )
        .map_err(|_| Error::unsupported("worker", "could not start Home worker thread"))?;
        Ok(RunningHomeWorker { thread, interrupt })
    }

    fn run(&mut self) -> Result<(), Error> {
        while self.interrupt.begin()? {
            self.turn()?;
            let now = self.work.home.clock()?;
            let timeout = self.work.wake_in(now);
            self.interrupt.wait(timeout)?;
        }
        Ok(())
    }
}

/// Stop or drop this handle before closing the Home. Both interrupt
/// the wait and join after the current synchronous operation returns.
#[must_use]
pub struct RunningHomeWorker {
    thread: BackgroundWorker<Result<(), Error>>,
    interrupt: Arc<Interrupt>,
}

impl RunningHomeWorker {
    /// True while the worker thread is alive, including while it waits.
    pub fn is_running(&self) -> bool {
        self.thread.is_running()
    }

    pub fn wake(&self) {
        self.interrupt.signal(false);
    }

    /// Join the worker and return any fatal error it encountered.
    pub fn stop(self) -> Result<(), Error> {
        self.thread.stop()?
    }
}
