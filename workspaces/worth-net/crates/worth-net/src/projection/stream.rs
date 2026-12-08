use std::{convert::Infallible, sync::Arc, time::Duration};

use bytes::Bytes;
use http_body::Frame;
use http_body_util::StreamBody;
use serde::Serialize;
use tokio::{
    sync::Notify,
    time::{sleep_until, Instant},
};
use worth_http::facade::{HttpStreamResponse, HttpWorkLease, ProblemDetails};
use worth_query_host::facade::primary_graph::BridgeLiveSubscriptionWake;

use super::{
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
    view: DisclosedView,
    peer_seq: u64,
    watcher: Option<ProjectionRevocationWatcher>,
    wake: Arc<BridgeLiveSubscriptionWake>,
    authority_wake: Arc<Notify>,
    generation: u64,
    transport: HttpWorkLease,
    pending: Option<Bytes>,
    expires: Instant,
    heartbeat: Instant,
    heartbeat_interval: Duration,
    refresh_due: bool,
    ended: bool,
}

impl PeerStream {
    pub(super) fn open(
        admission: PeerStreamAdmission,
    ) -> Result<HttpStreamResponse, ProblemDetails> {
        let ttl = admission.policy.lease_ttl;
        let lease = admission
            .signer
            .sign(admission.challenge, ttl)
            .map_err(|_| ProblemDetails::bad_request())?;
        let now = Instant::now();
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
        let state = Self {
            signer: admission.signer,
            scope: admission.scope,
            lease,
            view: admission.initial,
            peer_seq,
            watcher: Some(admission.watcher),
            wake: admission.wake,
            authority_wake: admission.authority_wake,
            generation: admission.generation,
            transport: admission.transport,
            pending: Some(initial),
            expires,
            heartbeat,
            heartbeat_interval,
            refresh_due: false,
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
            let tick = self.wait_to_refresh().await;
            let refreshed = self.refresh().await;
            if Instant::now() >= self.expires {
                continue;
            }
            match refreshed {
                Ok(refresh) => {
                    self.refresh_due = refresh.drain_native;
                    if let Some(next) = refresh.view {
                        match self.advance(next) {
                            Ok(Some(frame)) => return Some(frame),
                            Ok(None) => {}
                            Err(_) => return Some(self.terminate(SourceClosed::Lagged)),
                        }
                    }
                }
                Err(SourceClosed::Withdraw) => {
                    self.release_watcher();
                    self.ended = true;
                    return match self.advance(DisclosedView::new()) {
                        Ok(frame) => frame,
                        Err(_) => Some(self.terminate(SourceClosed::Lagged)),
                    };
                }
                Err(closed) => return Some(self.terminate(closed)),
            }
            if tick || Instant::now() >= self.heartbeat {
                self.heartbeat = Instant::now() + self.heartbeat_interval;
                return wire_frame(&ProjectionFrame::<()>::Heartbeat {
                    lease: self.lease.clone(),
                })
                .ok();
            }
        }
    }

    async fn wait_to_refresh(&mut self) -> bool {
        if std::mem::take(&mut self.refresh_due) {
            return false;
        }
        tokio::select! {
            biased;
            generation = self.wake.changed_since(self.generation) => {
                self.generation = generation;
                false
            }
            _ = self.authority_wake.notified() => false,
            _ = sleep_until(self.heartbeat) => true,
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

    fn advance(&mut self, next: DisclosedView) -> Result<Option<Bytes>, FrameEncodingDenied> {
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
        self.release_watcher();
        self.view.clear();
        wire_frame(&terminal_frame(closed)).expect("terminal frame fits")
    }

    fn release_watcher(&mut self) {
        if let Some(watcher) = self.watcher.take() {
            self.transport.release(watcher);
        }
    }
}

impl Drop for PeerStream {
    fn drop(&mut self) {
        self.release_watcher();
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
