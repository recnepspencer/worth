use std::{
    future::{pending, Future},
    sync::Arc,
    time::Duration,
};

use tokio::{
    sync::{watch, Notify},
    time::{Instant, Interval, MissedTickBehavior},
};
use worth_query_decl::facade::application_schema::ApplicationSchema;
use worth_query_host::{
    facade::{primary_graph::BridgeLiveSubscriptionWake, WorthQueryCommitWatchGuard},
    InstallableProgram,
};

use super::{
    source::{SourceBox, StreamEnd},
    LiveStreamPolicy, StreamContext,
};
use crate::{protocol::ProblemDetails, server::Phase};

pub(super) struct LiveStreamController {
    pub(super) wake: Arc<BridgeLiveSubscriptionWake>,
    generation: u64,
    authority: Arc<Notify>,
    recheck: Interval,
    heartbeat: Interval,
    expires: Option<Instant>,
    credential_expires: Instant,
    pub(super) phase: watch::Receiver<Phase>,
    _commits: WorthQueryCommitWatchGuard,
}

pub(super) enum StreamSignal {
    Refresh,
    Heartbeat,
    Stop(StreamStop),
}

pub(super) enum StreamStop {
    Shutdown,
    Revoked,
}

impl LiveStreamController {
    pub(super) fn open<S, P>(
        context: &StreamContext<S, P>,
        policy: LiveStreamPolicy,
    ) -> Result<Self, ProblemDetails>
    where
        S: ApplicationSchema,
        P: InstallableProgram<Schema = S>,
    {
        let now = Instant::now();
        let expires = policy
            .max_connection_lifetime
            .map(|limit| now.checked_add(limit).ok_or_else(ProblemDetails::internal))
            .transpose()?;
        let authority = Arc::new(Notify::new());
        let notice = authority.clone();
        let commits = context
            .home
            .on_commit(move || notice.notify_one())
            .map_err(|_| ProblemDetails::internal())?;
        Ok(Self {
            wake: Arc::default(),
            generation: 0,
            authority,
            // Idle global principal changes and process-local observations
            // can happen without a product publication.
            recheck: interval(now, Duration::from_millis(100)),
            heartbeat: interval(now, policy.heartbeat_interval),
            expires,
            credential_expires: context.principal.valid_until().into(),
            phase: context.phase(),
            _commits: commits,
        })
    }

    pub(super) async fn next(&mut self) -> StreamSignal {
        let stopped = self.stopped();
        tokio::select! {
            biased;
            stop = stopped => StreamSignal::Stop(stop),
            _ = self.heartbeat.tick() => StreamSignal::Heartbeat,
            generation = self.wake.changed_since(self.generation) => {
                self.generation = generation;
                StreamSignal::Refresh
            }
            _ = self.authority.notified() => StreamSignal::Refresh,
            _ = self.recheck.tick() => StreamSignal::Refresh,
        }
    }

    pub(super) fn stopped(&self) -> impl Future<Output = StreamStop> + Send + use<> {
        let mut phase = self.phase.clone();
        let expires = self.expires;
        let credential_expires = self.credential_expires;
        async move {
            tokio::select! {
                biased;
                _ = phase.wait_for(|phase| *phase != Phase::Serving) => StreamStop::Shutdown,
                _ = until(expires) => StreamStop::Shutdown,
                _ = tokio::time::sleep_until(credential_expires) => StreamStop::Revoked,
            }
        }
    }
}

pub(super) struct LiveSource<P: InstallableProgram> {
    pub(super) source: Option<SourceBox<P>>,
    pub(super) context: Arc<StreamContext<P::Schema, P>>,
}

impl<P> LiveSource<P>
where
    P: InstallableProgram + 'static,
    P::Schema: 'static,
{
    pub(super) async fn refresh(mut self) -> Result<(Self, Option<Vec<u8>>), StreamEnd> {
        let worker = self.context.worker.clone();
        worker
            .run(move || {
                let update = self
                    .source
                    .as_mut()
                    .expect("live source owns an open subscription")
                    .refresh(&self.context.session(), self.context.message_bytes)?;
                Ok((self, update))
            })
            .await
            .map_err(|_| StreamEnd::Failed)?
    }
}

impl<P: InstallableProgram> Drop for LiveSource<P> {
    fn drop(&mut self) {
        let source = self.source.take();
        let context = self.context.clone();
        self.context.worker.submit(move || {
            drop(source);
            drop(context);
        });
    }
}

fn interval(now: Instant, span: Duration) -> Interval {
    let mut interval = tokio::time::interval_at(now + span, span);
    interval.set_missed_tick_behavior(MissedTickBehavior::Skip);
    interval
}

async fn until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => pending().await,
    }
}
