//! A single outstanding job owns the matching completion slot. The pump
//! can coalesce invalidations while busy, but cannot queue a second job.
use super::{Error, Ordering, Shutdown};
use std::{
    sync::mpsc::{self, Receiver, SyncSender, TryRecvError},
    time::Duration,
};
use worth_query_host::Error as HostError;

pub(crate) fn launch_worker(
    name: &'static str,
    work: impl FnOnce() + Send + 'static,
) -> Result<std::thread::JoinHandle<()>, Error> {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(work)
        .map_err(|_| Error::Transport)
}
type Completion = Result<i64, HostError>;
pub(super) struct Worker<I> {
    launch: SyncSender<I>,
    done: Receiver<Completion>,
    busy: bool,
    dirty: bool,
    at: i64,
}

impl<I: Send + 'static> Worker<I> {
    pub(super) fn new(
        stop: Shutdown,
        mut run: impl FnMut(I) -> Completion + Send + 'static,
    ) -> Result<Self, Error> {
        let (launch, work) = mpsc::sync_channel(1);
        let (finish, done) = mpsc::sync_channel(1);
        launch_worker("worth-net-home", move || {
            while let Ok(job) = work.recv() {
                let result = if stop.requested.load(Ordering::Acquire) {
                    Ok(i64::MAX)
                } else {
                    // Dropping a panicking driver leaves the durable reservation
                    // intact. Wake the owner even on an abnormal worker exit.
                    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(job))) {
                        Ok(result) => result,
                        Err(_) => {
                            drop(finish);
                            drop(stop.wake.wake());
                            return;
                        }
                    }
                };
                if finish.send(result).is_err() || stop.wake.wake().is_err() {
                    return;
                }
            }
        })?;
        Ok(Self {
            launch,
            done,
            busy: false,
            dirty: true,
            at: i64::MAX,
        })
    }
    pub(super) fn pump(&mut self, now: i64, changed: bool, job: I) -> Result<i64, Error> {
        self.dirty |= changed;
        if self.busy {
            match self.done.try_recv() {
                Ok(result) => {
                    self.busy = false;
                    self.at = result?;
                }
                Err(TryRecvError::Empty) => return Ok(i64::MAX),
                Err(TryRecvError::Disconnected) => return Err(Error::Transport),
            }
        }
        if self.dirty || now >= self.at {
            self.launch.try_send(job).map_err(|_| Error::Transport)?;
            self.busy = true;
            self.dirty = false;
            self.at = i64::MAX;
        }
        Ok(self.at)
    }
    pub(super) fn drain(&mut self) -> Result<(), Error> {
        if self.busy {
            let result = self
                .done
                .recv_timeout(Duration::from_secs(5))
                .map_err(|_| Error::Busy)?;
            self.busy = false;
            result?;
        }
        Ok(())
    }
}
