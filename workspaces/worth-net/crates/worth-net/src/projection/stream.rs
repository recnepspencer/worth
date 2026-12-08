use std::{convert::Infallible, sync::Arc, time::Duration};

use bytes::Bytes;
use http_body::Frame;
use http_body_util::StreamBody;
use serde::Serialize;
use tokio::{
    sync::Notify,
    task::JoinHandle,
    time::{sleep_until, Instant},
};
use worth_http::facade::{HttpStreamResponse, HttpWorkLease, ProblemDetails};
use worth_query_host::facade::primary_graph::BridgeLiveSubscriptionWake;

use super::{
    buffer::{BufferedProjection, ProjectionBuffer},
    source::{DisclosedView, ProjectionRefresh, ProjectionRevocationWatcher, SourceClosed},
    ProjectionCursor, ProjectionDiffer, ProjectionFrame, ProjectionFreshnessPolicy,
    ProjectionLease, ProjectionLeaseSigner, ProjectionRevocationReason, ProjectionRoutePolicy,
};
use crate::wire::{
    bounded_json, encode_frame, FrameEncodingDenied, CONTENT_TYPE, MAX_PAYLOAD_BYTES,
};

pub(super) struct PeerStreamAdmission {
    pub(super) signer: Arc<ProjectionLeaseSigner>,
    pub(super) policy: ProjectionRoutePolicy,
    pub(super) scope: [u8; 32],
    pub(super) challenge: [u8; 32],
    pub(super) credential_expires: std::time::Instant,
    pub(super) freshness: ProjectionFreshnessPolicy,
    pub(super) initial: DisclosedView,
    pub(super) watcher: ProjectionRevocationWatcher,
    pub(super) wake: Arc<BridgeLiveSubscriptionWake>,
    pub(super) authority_wake: Arc<Notify>,
    pub(super) generation: u64,
    pub(super) transport: HttpWorkLease,
}

pub(super) struct PeerStream {
    signer: Arc<ProjectionLeaseSigner>,
    scope: [u8; 32],
    lease: ProjectionLease,
    view: Arc<DisclosedView>,
    peer_seq: u64,
    buffer: Arc<ProjectionBuffer>,
    producer: JoinHandle<()>,
    pending: Option<Bytes>,
    expires: Instant,
    heartbeat: Instant,
    heartbeat_interval: Duration,
    ended: bool,
}

struct ProjectionSource {
    watcher: Option<ProjectionRevocationWatcher>,
    wake: Arc<BridgeLiveSubscriptionWake>,
    authority_wake: Arc<Notify>,
    generation: u64,
    expires: Instant,
    buffer: Arc<ProjectionBuffer>,
    transport: HttpWorkLease,
}

impl PeerStream {
    pub(super) fn open(
        admission: PeerStreamAdmission,
    ) -> Result<HttpStreamResponse, ProblemDetails> {
        let now = Instant::now();
        let credential_remaining =
            Instant::from_std(admission.credential_expires).saturating_duration_since(now);
        if credential_remaining.as_millis() == 0 {
            return Err(ProblemDetails::unauthenticated());
        }
        let ttl = admission.policy.lease_ttl.min(credential_remaining);
        let lease = admission
            .signer
            .sign(admission.challenge, ttl)
            .map_err(|_| ProblemDetails::bad_request())?;
        let expires = now
            .checked_add(ttl)
            .ok_or_else(ProblemDetails::bad_request)?;
        let heartbeat_interval = ttl / 2;
        let heartbeat = now + heartbeat_interval;

        let peer_seq = match admission.freshness {
            ProjectionFreshnessPolicy::FreshSnapshot => 0,
            ProjectionFreshnessPolicy::ResumeFrom(cursor)
                if cursor.matches(&admission.signer, &admission.scope, &admission.initial) =>
            {
                cursor.peer_seq()
            }
            ProjectionFreshnessPolicy::ResumeFrom(_) => {
                return Ok(terminal_response(ProjectionFrame::Lagged {
                    resume_required: true,
                }));
            }
        };
        let initial = wire_frame(&ProjectionFrame::Snapshot {
            rows: admission
                .initial
                .iter()
                .map(|(key, row)| (key.clone(), row))
                .collect(),
            cursor: ProjectionCursor::issue(
                &admission.signer,
                &admission.scope,
                peer_seq,
                &admission.initial,
            ),
            lease: lease.clone(),
        })
        .map_err(|_| ProblemDetails::bad_request())?;
        let view = Arc::new(admission.initial);
        let buffer = Arc::new(ProjectionBuffer::new(
            view.clone(),
            admission.policy.backpressure,
        ));
        let producer = tokio::spawn(
            ProjectionSource {
                watcher: Some(admission.watcher),
                wake: admission.wake,
                authority_wake: admission.authority_wake,
                generation: admission.generation,
                expires,
                buffer: buffer.clone(),
                transport: admission.transport,
            }
            .run(),
        );
        let state = Self {
            signer: admission.signer,
            scope: admission.scope,
            lease,
            view,
            peer_seq,
            buffer,
            producer,
            pending: Some(initial),
            expires,
            heartbeat,
            heartbeat_interval,
            ended: false,
        };
        let body = futures_util::stream::unfold(state, |mut stream| async move {
            let bytes = stream.next_frame().await?;
            Some((Ok::<_, Infallible>(Frame::data(bytes)), stream))
        });
        Ok(HttpStreamResponse::new(CONTENT_TYPE, StreamBody::new(body)))
    }

    async fn next_frame(&mut self) -> Option<Bytes> {
        if self.ended {
            return None;
        }
        loop {
            if Instant::now() >= self.expires {
                return Some(self.terminate(SourceClosed::Revoked(
                    ProjectionRevocationReason::LeaseExpired,
                )));
            }
            if let Some(initial) = self.pending.take() {
                return Some(initial);
            }
            let buffered = tokio::select! {
                biased;
                _ = sleep_until(self.expires) => continue,
                next = self.buffer.next() => next,
                _ = sleep_until(self.heartbeat) => {
                    self.heartbeat = Instant::now() + self.heartbeat_interval;
                    return wire_frame(&ProjectionFrame::<()>::Heartbeat {
                        lease: self.lease.clone(),
                    }).ok();
                }
            };
            match buffered {
                BufferedProjection::View(next) => match self.advance(next) {
                    Ok(Some(frame)) => return Some(frame),
                    Ok(None) => {}
                    Err(_) => return Some(self.terminate(SourceClosed::Lagged)),
                },
                BufferedProjection::Closed(SourceClosed::Withdraw) => {
                    self.ended = true;
                    return match self.advance(Arc::default()) {
                        Ok(frame) => frame,
                        Err(_) => Some(self.terminate(SourceClosed::Lagged)),
                    };
                }
                BufferedProjection::Closed(closed) => return Some(self.terminate(closed)),
            }
        }
    }

    fn advance(&mut self, next: Arc<DisclosedView>) -> Result<Option<Bytes>, FrameEncodingDenied> {
        let diff = ProjectionDiffer::between(&self.view, &next);
        if diff.is_empty() {
            return Ok(None);
        }
        let peer_seq = diff
            .next_peer_seq(self.peer_seq)
            .ok_or(FrameEncodingDenied)?;
        let delta = ProjectionFrame::Delta {
            peer_seq,
            lease: self.lease.clone(),
            upserts: diff
                .upserts
                .into_iter()
                .map(|(key, row)| (key.clone(), row))
                .collect(),
            withdraws: diff.withdraws.into_iter().cloned().collect(),
            cursor: ProjectionCursor::issue(&self.signer, &self.scope, peer_seq, &next),
        };
        let frame = wire_frame(&delta)?;
        self.peer_seq = peer_seq;
        self.view = next;
        Ok(Some(frame))
    }

    fn terminate(&mut self, closed: SourceClosed) -> Bytes {
        self.ended = true;
        self.producer.abort();
        self.view = Arc::default();
        wire_frame(&terminal_frame(closed)).expect("terminal frame fits")
    }
}

impl Drop for PeerStream {
    fn drop(&mut self) {
        self.producer.abort();
    }
}

impl ProjectionSource {
    async fn run(mut self) {
        let mut drain_native = false;
        loop {
            if !drain_native && !self.wait_to_refresh().await {
                return;
            }
            match self.refresh().await {
                Ok(refresh) => {
                    drain_native = refresh.drain_native;
                    if let Some(next) = refresh.view {
                        if !self.buffer.observe(next) {
                            return;
                        }
                    }
                }
                Err(closed) => {
                    self.buffer.close(closed);
                    return;
                }
            }
        }
    }

    async fn wait_to_refresh(&mut self) -> bool {
        tokio::select! {
            biased;
            _ = self.transport.draining() => false,
            _ = sleep_until(self.expires) => false,
            generation = self.wake.changed_since(self.generation) => {
                self.generation = generation;
                true
            }
            _ = self.authority_wake.notified() => true,
        }
    }

    async fn refresh(&mut self) -> Result<ProjectionRefresh, SourceClosed> {
        let mut watcher = self.watcher.take().expect("live projection has a watcher");
        let deadline = self.expires.into_std();
        let (watcher, outcome) = self
            .transport
            .run_blocking(move || {
                let outcome = watcher(deadline);
                (watcher, outcome)
            })
            .await
            .ok_or(SourceClosed::Revoked(
                ProjectionRevocationReason::Unavailable,
            ))?;
        self.watcher = Some(watcher);
        outcome
    }
}

impl Drop for ProjectionSource {
    fn drop(&mut self) {
        if let Some(watcher) = self.watcher.take() {
            self.transport.release(watcher);
        }
    }
}

fn terminal_frame(closed: SourceClosed) -> ProjectionFrame<()> {
    match closed {
        SourceClosed::Revoked(reason) => ProjectionFrame::Revoked { reason },
        SourceClosed::Withdraw => ProjectionFrame::Revoked {
            reason: ProjectionRevocationReason::AuthorityChanged,
        },
        SourceClosed::Lagged => ProjectionFrame::Lagged {
            resume_required: true,
        },
    }
}

fn terminal_response(frame: ProjectionFrame<()>) -> HttpStreamResponse {
    let bytes = wire_frame(&frame).expect("terminal frame fits");
    let body = http_body_util::Full::new(bytes);
    HttpStreamResponse::new(CONTENT_TYPE, body)
}

fn wire_frame<Row: Serialize>(frame: &ProjectionFrame<Row>) -> Result<Bytes, FrameEncodingDenied> {
    encode_frame(&bounded_json(frame, MAX_PAYLOAD_BYTES)?)
}
