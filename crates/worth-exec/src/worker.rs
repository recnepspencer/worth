//! One joinable thread for a long-lived driver outside request evaluation.

use std::thread::{self, JoinHandle};

/// Owns one driver and its interrupt. Stopping waits for the current
/// operation to return, including any synchronous I/O it performs.
#[must_use]
pub struct BackgroundWorker<T> {
    handle: Option<JoinHandle<T>>,
    interrupt: Box<dyn Fn() + Send + Sync>,
}

impl<T: Send + 'static> BackgroundWorker<T> {
    /// Start one driver. The interrupt must request termination and wake
    /// any pending wait without waiting for the driver itself.
    pub fn spawn(
        name: &str,
        run: impl FnOnce() -> T + Send + 'static,
        interrupt: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let handle = thread::Builder::new().name(name.to_owned()).spawn(run)?;
        Ok(Self {
            handle: Some(handle),
            interrupt: Box::new(interrupt),
        })
    }
}

impl<T> BackgroundWorker<T> {
    /// Whether the driver thread has yet to finish.
    pub fn is_running(&self) -> bool {
        self.handle
            .as_ref()
            .is_some_and(|handle| !handle.is_finished())
    }

    /// Interrupt the driver and collect its result.
    pub fn stop(mut self) -> Result<T, crate::Error> {
        self.shutdown()?.ok_or(crate::Error::Cancelled)
    }

    fn shutdown(&mut self) -> Result<Option<T>, crate::Error> {
        let Some(handle) = self.handle.take() else {
            return Ok(None);
        };
        (self.interrupt)();
        // A callback may release the last owner on the driver itself.
        if handle.thread().id() == thread::current().id() {
            return Ok(None);
        }
        handle
            .join()
            .map(Some)
            .map_err(|_| crate::Error::WorkerPanicked { index: 0 })
    }
}

impl<T> Drop for BackgroundWorker<T> {
    fn drop(&mut self) {
        drop(self.shutdown());
    }
}
