use std::{sync::Arc, time::Duration};

use worth_query_decl::facade::application_schema::ApplicationSchema;
use worth_query_host::{
    facade::{
        admission::authenticated_principal::{
            WorthQueryCancellationSource, WorthQueryRequestScope,
        },
        DEFAULT_HOST_EXECUTION_POLICY,
    },
    Home, HomeCloseWithRefused, InstallableProgram,
};

use super::Server;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HttpDrainReport {
    pub in_flight_at_fence: usize,
    pub cancelled_at_deadline: usize,
    pub in_flight: usize,
}

pub enum HttpDrainError<P: InstallableProgram> {
    InvalidGrace,
    GraceElapsed(HttpDrainReport),
    HomeClose(HomeCloseWithRefused<P>),
    HomeCloseTask,
}

impl<P: InstallableProgram> std::fmt::Debug for HttpDrainError<P> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidGrace => formatter.write_str("InvalidGrace"),
            Self::GraceElapsed(report) => {
                formatter.debug_tuple("GraceElapsed").field(report).finish()
            }
            Self::HomeClose(refusal) => formatter.debug_tuple("HomeClose").field(refusal).finish(),
            Self::HomeCloseTask => formatter.write_str("HomeCloseTask"),
        }
    }
}

pub struct HttpServerHandle<S: ApplicationSchema, P: InstallableProgram<Schema = S>> {
    pub(super) inner: Arc<Server<S, P>>,
}

impl<S: ApplicationSchema, P: InstallableProgram<Schema = S>> Clone for HttpServerHandle<S, P> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

pub(super) enum HomeCustody<P: InstallableProgram> {
    Owned(Arc<Home<P>>),
    Shared(Arc<Home<P>>),
    Closing,
    Closed,
    CloseRefused(HomeCloseWithRefused<P>),
    CloseTaskFailed,
}

impl<S: ApplicationSchema, P: InstallableProgram<Schema = S>> HttpServerHandle<S, P> {
    pub fn is_ready(&self) -> bool {
        !self.inner.gate.is_draining()
    }

    pub fn in_flight(&self) -> usize {
        self.inner.gate.in_flight()
    }

    /// Count cancelled calls whose blocking work has yet to release admission.
    pub fn cancelled_in_flight(&self) -> usize {
        self.inner.gate.cancelled_in_flight()
    }

    /// Sessions opened by this transport since the server was built.
    pub fn opened_sessions(&self) -> u64 {
        self.inner
            .opened_sessions
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Fence admissions and give the HTTP connections and requests up to grace to settle.
    /// Once they settle, close the owned Home under its own execution budget.
    /// If grace elapses, cancellation is issued and a later call can await settlement.
    pub async fn graceful_shutdown(
        &self,
        grace: Duration,
    ) -> Result<HttpDrainReport, HttpDrainError<P>> {
        let now = tokio::time::Instant::now();
        let deadline = now.checked_add(grace).ok_or(HttpDrainError::InvalidGrace)?;
        let at_fence = self.inner.gate.begin_drain();
        let drain = async {
            let serial = self.inner.drain.lock().await;
            self.inner.gate.wait_idle().await;
            serial
        };
        match tokio::time::timeout_at(deadline, drain).await {
            Ok(_serial) => {
                self.close_home().await?;
                Ok(HttpDrainReport {
                    in_flight_at_fence: at_fence,
                    cancelled_at_deadline: 0,
                    in_flight: 0,
                })
            }
            Err(_) => {
                let cancelled_at_deadline = self.inner.gate.force();
                Err(HttpDrainError::GraceElapsed(HttpDrainReport {
                    in_flight_at_fence: at_fence,
                    cancelled_at_deadline,
                    in_flight: self.in_flight(),
                }))
            }
        }
    }

    async fn close_home(&self) -> Result<(), HttpDrainError<P>> {
        let inner = &self.inner;
        inner.live_worker.lock().unwrap().take();
        loop {
            let completed = inner.closed.notified();
            {
                let mut custody = inner.home.lock().unwrap();
                match std::mem::replace(&mut *custody, HomeCustody::Closing) {
                    HomeCustody::Owned(owner) => {
                        let Ok(home) = Arc::try_unwrap(owner) else {
                            *custody = HomeCustody::CloseTaskFailed;
                            return Err(HttpDrainError::HomeCloseTask);
                        };
                        let inner = inner.clone();
                        tokio::task::spawn_blocking(move || {
                            let next =
                                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    let scope = WorthQueryRequestScope::new(
                                        Some(
                                            std::time::Instant::now()
                                                + inner.limits.request_timeout,
                                        ),
                                        WorthQueryCancellationSource::new().token(),
                                        home.clock().clone(),
                                    );
                                    home.close_with_policy_in_scope(
                                        DEFAULT_HOST_EXECUTION_POLICY,
                                        &scope,
                                    )
                                }));
                            *inner.home.lock().unwrap() = match next {
                                Ok(Ok(closed)) => {
                                    closed.reclaim();
                                    HomeCustody::Closed
                                }
                                Ok(Err(refused)) => HomeCustody::CloseRefused(refused),
                                Err(_) => HomeCustody::CloseTaskFailed,
                            };
                            inner.closed.notify_one();
                        });
                    }
                    HomeCustody::Closing => {}
                    HomeCustody::Closed | HomeCustody::Shared(_) => {
                        *custody = HomeCustody::Closed;
                        return Ok(());
                    }
                    HomeCustody::CloseRefused(refused) => {
                        *custody = HomeCustody::CloseTaskFailed;
                        return Err(HttpDrainError::HomeClose(refused));
                    }
                    HomeCustody::CloseTaskFailed => {
                        *custody = HomeCustody::CloseTaskFailed;
                        return Err(HttpDrainError::HomeCloseTask);
                    }
                }
            }
            completed.await;
        }
    }
}
