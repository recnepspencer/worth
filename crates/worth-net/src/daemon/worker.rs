//! A bounded I/O handoff. Only graph starts can enter the executor.
use super::{Error, HostError, IssuedWork, Operation, Ordering, Shutdown};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::time::Duration;

type Completion = (IssuedWork, Result<(), HostError>);
pub(super) struct Worker {
    launch: SyncSender<(IssuedWork, Operation)>,
    done: Receiver<Completion>,
    outstanding: usize,
}

impl Worker {
    pub(super) fn new(stop: Shutdown) -> Result<Self, Error> {
        // One slot for each possible simultaneous graph start.
        let (launch, work) = mpsc::sync_channel::<(IssuedWork, Operation)>(3);
        let (finish, done) = mpsc::sync_channel(3);
        std::thread::Builder::new()
            .name("worth-net-home".into())
            .spawn(move || {
                for (job, run) in work {
                    let result = if stop.requested.load(Ordering::Acquire) {
                        Ok(())
                    } else {
                        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)) {
                            Ok(result) => result,
                            Err(_) => {
                                drop(finish);
                                drop(stop.wake.wake());
                                return;
                            }
                        }
                    };
                    let fatal = result.as_ref().is_err_and(HostError::is_fatal);
                    if finish.send((job, result)).is_err() || stop.wake.wake().is_err() || fatal {
                        return;
                    }
                }
            })
            .map_err(|_| Error::Transport)?;
        Ok(Self {
            launch,
            done,
            outstanding: 0,
        })
    }

    pub(super) fn submit(&mut self, job: IssuedWork, operation: Operation) -> Result<(), Error> {
        self.launch
            .try_send((job, operation))
            .map_err(|_| Error::Transport)?;
        self.outstanding += 1;
        Ok(())
    }

    pub(super) fn completed(&mut self) -> Result<Vec<Completion>, Error> {
        let mut completed = Vec::new();
        while self.outstanding > 0 {
            match self.done.try_recv() {
                Ok((job, result)) => {
                    self.outstanding -= 1;
                    let fatal = result.as_ref().is_err_and(HostError::is_fatal);
                    completed.push((job, result));
                    if fatal {
                        break;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Err(Error::Transport),
            }
        }
        Ok(completed)
    }

    pub(super) fn drain(&mut self) -> Result<(), Error> {
        while self.outstanding > 0 {
            let (_, result) = self
                .done
                .recv_timeout(Duration::from_secs(5))
                .map_err(|_| Error::Busy)?;
            self.outstanding -= 1;
            result?;
        }
        Ok(())
    }
}
