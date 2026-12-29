//! A bounded handoff from a reactor to threads that may block.
use crate::Error;
use mio::Waker;
use std::{
    num::NonZeroUsize,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError},
        Arc, Mutex,
    },
    time::Duration,
};

type Job<R> = Box<dyn FnOnce() -> R + Send>;

/// A job's ticket and what it returned, or `None` if it panicked.
pub type Finished<T, R> = (T, Option<R>);

/// Runs submitted jobs on a fixed set of threads and wakes the reactor as
/// each one ends. Every ticket `T` comes back with its own job's result.
/// Dropping the worker abandons queued and running jobs without waiting.
pub struct Worker<T, R> {
    jobs: Sender<(T, Job<R>)>,
    finished: Receiver<Finished<T, R>>,
    capacity: NonZeroUsize,
    outstanding: usize,
    stopped: Arc<AtomicBool>,
}

impl<T: Send + 'static, R: Send + 'static> Worker<T, R> {
    /// At most `capacity` jobs may be queued, running or unread. A result
    /// accepted by `last` stops the whole pool from starting further jobs.
    /// Already running jobs still return their own results.
    pub fn new(
        name: &str,
        threads: NonZeroUsize,
        capacity: NonZeroUsize,
        waker: &Arc<Waker>,
        last: fn(&Option<R>) -> bool,
    ) -> Result<Self, Error> {
        let (jobs, queue) = mpsc::channel::<(T, Job<R>)>();
        let (finish, finished) = mpsc::channel();
        let queue = Arc::new(Mutex::new(queue));
        let stopped = Arc::new(AtomicBool::new(false));
        for _ in 0..threads.get() {
            let stopped = stopped.clone();
            let (queue, finish, waker) = (queue.clone(), finish.clone(), waker.clone());
            std::thread::Builder::new()
                .name(name.into())
                .spawn(move || run(&queue, &finish, &waker, last, &stopped))
                .map_err(|_| Error::Transport)?;
        }
        Ok(Self {
            jobs,
            finished,
            capacity,
            outstanding: 0,
            stopped,
        })
    }

    pub fn submit(
        &mut self,
        ticket: T,
        job: impl FnOnce() -> R + Send + 'static,
    ) -> Result<(), Error> {
        if self.stopped.load(Ordering::Acquire) {
            return Err(Error::Transport);
        }
        if self.outstanding >= self.capacity.get() {
            return Err(Error::Busy);
        }
        self.jobs
            .send((ticket, Box::new(job)))
            .map_err(|_| Error::Transport)?;
        self.outstanding += 1;
        Ok(())
    }

    /// The next job that has ended, without waiting for one.
    pub fn completed(&mut self) -> Result<Option<Finished<T, R>>, Error> {
        if self.outstanding == 0 {
            return Ok(None);
        }
        match self.finished.try_recv() {
            Ok(finished) => {
                self.outstanding -= 1;
                Ok(Some(finished))
            }
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(Error::Transport),
        }
    }

    /// The next job to end, or `None` once every job has. A job that runs
    /// past `patience` is `Busy` and can be waited for again.
    pub fn drain(&mut self, patience: Duration) -> Result<Option<Finished<T, R>>, Error> {
        if self.outstanding == 0 {
            return Ok(None);
        }
        match self.finished.recv_timeout(patience) {
            Ok(finished) => {
                self.outstanding -= 1;
                Ok(Some(finished))
            }
            Err(RecvTimeoutError::Timeout) => Err(Error::Busy),
            Err(RecvTimeoutError::Disconnected) => Err(Error::Transport),
        }
    }
}

fn run<T, R>(
    queue: &Mutex<Receiver<(T, Job<R>)>>,
    finish: &Sender<Finished<T, R>>,
    waker: &Waker,
    last: fn(&Option<R>) -> bool,
    stopped: &AtomicBool,
) {
    while !stopped.load(Ordering::Acquire)
        && let Some((ticket, job)) = next(queue)
    {
        if stopped.load(Ordering::Acquire) {
            return;
        }
        let result = catch_unwind(AssertUnwindSafe(job)).ok();
        if last(&result) {
            stopped.store(true, Ordering::Release);
        }
        if finish.send((ticket, result)).is_err() || waker.wake().is_err() {
            return;
        }
    }
}

/// Idle threads take turns waiting on the queue. None holds it while a
/// job runs.
fn next<J>(queue: &Mutex<Receiver<J>>) -> Option<J> {
    queue.lock().unwrap_or_else(|e| e.into_inner()).recv().ok()
}
