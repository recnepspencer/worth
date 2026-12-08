use std::{future::pending, net::SocketAddr, sync::Arc, time::Duration};

use tokio::{
    sync::Notify,
    task::JoinHandle,
    time::{sleep_until, Instant},
};
use worth_http::facade::{
    HttpDrainError, HttpDrainReport, HttpListener, HttpServerError, HttpWorkLease, WorthHttpServer,
};
use worth_query_host::{
    facade::{
        admission::authenticated_principal::{
            WorthQueryCancellationSource, WorthQueryLocalProcessPrincipal,
        },
        WorthQueryCommitWatchGuard, WorthQueryOwnedSession,
    },
    InstallableProgram,
};

use super::{DaemonPumpError, DaemonPumpPolicy};

/// Runs installed maintenance through the serving transport's shutdown fence.
pub struct WorthNetDaemon<P: InstallableProgram> {
    server: WorthHttpServer<P::Schema, P>,
    wake: Arc<Notify>,
    cancellation: WorthQueryCancellationSource,
    worker: Option<JoinHandle<Result<(), DaemonPumpError>>>,
}

impl<P: InstallableProgram> WorthNetDaemon<P> {
    pub fn start(
        server: WorthHttpServer<P::Schema, P>,
        principal: WorthQueryLocalProcessPrincipal,
        policy: DaemonPumpPolicy<P>,
    ) -> Result<Self, DaemonPumpError> {
        if policy.work_timeout.is_zero()
            || Instant::now().checked_add(policy.work_timeout).is_none()
        {
            return Err(DaemonPumpError::InvalidDeadline);
        }
        let (lease, session) = server
            .handle()
            .admit_worker(principal)
            .map_err(DaemonPumpError::Worker)?;
        let cancellation = lease.cancellation_source();
        let wake = Arc::new(Notify::new());
        let commit_wake = wake.clone();
        let watch = session
            .on_commit(move || commit_wake.notify_one())
            .map_err(DaemonPumpError::Watch)?;
        let worker = tokio::spawn(
            Pump {
                policy,
                wake: wake.clone(),
                custody: PumpCustody {
                    session,
                    _watch: watch,
                    lease,
                },
            }
            .run(),
        );
        Ok(Self {
            server,
            wake,
            cancellation,
            worker: Some(worker),
        })
    }

    pub async fn listen(&self, address: SocketAddr) -> Result<HttpListener, HttpServerError> {
        if !address.ip().is_loopback() && !self.server.requires_mutual_tls() {
            return Err(HttpServerError::MutualTlsRequired);
        }
        self.server.listen(address).await
    }

    /// Wake the pump when an application-owned source becomes ready.
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    pub async fn graceful_shutdown(
        &mut self,
        grace: Duration,
    ) -> Result<(HttpDrainReport, Result<(), DaemonPumpError>), HttpDrainError<P>> {
        let report = self.server.handle().graceful_shutdown(grace).await?;
        let worker = match self.worker.as_mut() {
            Some(worker) => worker.await.unwrap_or(Err(DaemonPumpError::WorkerStopped)),
            None => Ok(()),
        };
        self.worker.take();
        Ok((report, worker))
    }
}

impl<P: InstallableProgram> Drop for WorthNetDaemon<P> {
    fn drop(&mut self) {
        self.cancellation.cancel();
        if let Some(worker) = &self.worker {
            worker.abort();
        }
    }
}

struct Pump<P: InstallableProgram> {
    policy: DaemonPumpPolicy<P>,
    wake: Arc<Notify>,
    custody: PumpCustody<P>,
}

struct PumpCustody<P: InstallableProgram> {
    session: WorthQueryOwnedSession<P::Schema, P>,
    _watch: WorthQueryCommitWatchGuard,
    lease: HttpWorkLease,
}

impl<P: InstallableProgram> Pump<P> {
    async fn run(self) -> Result<(), DaemonPumpError> {
        let custody = self.custody;
        let mut policy = self.policy;
        let wake = self.wake;
        let lease = &custody.lease;
        loop {
            let session = custody.session.clone();
            let cancellation = lease.cancellation();
            let work = lease.run_blocking(move || {
                let outcome = session
                    .with_session(|session| {
                        let deadline = std::time::Instant::now() + policy.work_timeout;
                        let session = session
                            .clone()
                            .with_cancellation(cancellation)
                            .with_deadline(Some(deadline));
                        pump_once(&session, &mut policy)
                    })
                    .map_err(|_| DaemonPumpError::HomeClosed);
                (policy, outcome)
            });
            let (next_policy, outcome) = tokio::select! {
                biased;
                _ = lease.draining() => return Ok(()),
                result = work => result.ok_or(DaemonPumpError::WorkerStopped)?,
            };
            policy = next_policy;
            let deadline = outcome??;
            tokio::select! {
                biased;
                _ = lease.draining() => return Ok(()),
                _ = wake.notified() => {},
                _ = sleep_to_wake(deadline) => {},
            }
        }
    }
}

fn pump_once<P: InstallableProgram>(
    session: &worth_query_host::Session<'_, P>,
    policy: &mut DaemonPumpPolicy<P>,
) -> Result<Option<Instant>, DaemonPumpError> {
    let mut next_wake = None;
    for probe in &mut policy.wake_probes {
        if let Some(deadline) = probe(session)? {
            next_wake =
                Some(next_wake.map_or(deadline, |previous: Instant| previous.min(deadline)));
        }
    }
    if let Some(aftermath) = &mut policy.aftermath {
        aftermath(session)?;
    }
    if let Some(sweep) = &mut policy.staging_gc {
        sweep(session)?;
    }
    Ok(next_wake)
}

async fn sleep_to_wake(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => sleep_until(deadline).await,
        None => pending().await,
    }
}
