use super::{lease, Service};
use crate::{
    lease::Lease, projection::Slot, queue::Queue, tls::Channel, wire, Error, Progress,
    ProjectionValue, WorthFrame, MAX_FRAME_BYTES,
};
use aws_lc_rs::signature::KeyPair;
use mio::Waker;
use rustls::ServerConfig;
use std::{io::Write, sync::Arc};
use worth_http::WorthProgram;

pub(crate) struct Peer {
    tls: Channel,
    decoder: wire::Decoder,
    authenticated: bool,
    stream: Option<Subscription>,
    queue: Option<Box<Queue>>,
    until: i64,
    closing: bool,
    started: bool,
}
struct Subscription {
    slot: Arc<Slot>,
    sequence: u64,
    seen: u64,
}
impl Peer {
    pub(super) fn new(tls: Arc<ServerConfig>, now: i64) -> Result<Self, Error> {
        Ok(Self {
            tls: Channel::new(tls)?,
            decoder: wire::Decoder::default(),
            authenticated: false,
            stream: None,
            queue: None,
            until: now.saturating_add(lease::LIFETIME),
            closing: false,
            started: false,
        })
    }
    pub(crate) fn deadline(&self) -> Option<i64> {
        Some(self.until)
    }
    pub(super) fn blob(&mut self, stream: u32, data: &[u8]) -> Result<(), Error> {
        if self.stream.is_none() || self.closing {
            return Err(Error::Unauthorized);
        }
        self.queue.get_or_insert_default().blob(stream, data)
    }
    fn finish(&mut self, frame: WorthFrame, now: i64) -> Result<(), Error> {
        self.stream = None;
        self.queue.get_or_insert_default().terminal(frame)?;
        // Rustls has already spent the record number once encryption starts.
        // Never release stale ciphertext or skip a record on a surviving TLS stream.
        if self.started {
            return Err(Error::Unauthorized);
        }
        self.closing = true;
        self.until = now.saturating_add(lease::LIFETIME);
        Ok(())
    }
    fn authorized<P: WorthProgram>(&self, service: &Service<P>, now: i64) -> bool {
        self.tls
            .identity()
            .and_then(|id| service.active(&id.directory))
            .is_ok_and(|id| self.stream.as_ref().is_none_or(|s| s.slot.principal == id))
            && self
                .stream
                .as_ref()
                .is_none_or(|s| s.slot.boundary.is_none_or(|t| now < t) && s.slot.authorized())
    }
    fn command<P: WorthProgram>(
        &mut self,
        service: &mut Service<P>,
        waker: &Arc<Waker>,
        now: i64,
        frame: WorthFrame,
    ) -> Result<(), Error> {
        let (path, params, resume) = match frame {
            WorthFrame::Subscribe { path, params } => (path, params, None),
            WorthFrame::Resume {
                path,
                params,
                cursor,
            } => (path, params, Some(cursor)),
            WorthFrame::Credit { stream, frames } => {
                return self.queue.get_or_insert_default().grant(stream, frames)
            }
            WorthFrame::KeepAlive => {
                let sub = self.stream.as_ref().ok_or(Error::Invalid)?;
                self.until = expiry(now, &sub.slot);
                self.queue.get_or_insert_default().ack(sub.sequence)?;
                return self.publish(service, None, true);
            }
            WorthFrame::Unsubscribe => return self.finish(WorthFrame::Withdraw, now),
            WorthFrame::Reset { .. }
            | WorthFrame::Delta { .. }
            | WorthFrame::Ack { .. }
            | WorthFrame::BlobChunk(_)
            | WorthFrame::UpToDate { .. }
            | WorthFrame::Revoked
            | WorthFrame::Withdraw
            | WorthFrame::Answer(_)
            | WorthFrame::Action { .. } => return Err(Error::Invalid),
        };
        self.subscribe(service, waker, now, path, params, resume)
    }
    fn subscribe<P: WorthProgram>(
        &mut self,
        service: &mut Service<P>,
        waker: &Arc<Waker>,
        now: i64,
        path: String,
        params: ProjectionValue,
        resume: Option<String>,
    ) -> Result<(), Error> {
        if self.stream.is_some() {
            return Err(Error::Invalid);
        }
        let ProjectionValue::Params(params) = params else {
            return Err(Error::Invalid);
        };
        let identity = self.tls.identity()?;
        let session = service.open_session(&identity.directory)?;
        let audience = lease::audience(&identity.fingerprint, &path, &params);
        let slot = service
            .routes
            .join(session, &path, &params, audience, waker)?;
        self.until = expiry(now, &slot);
        let previous = resume.and_then(|cursor| {
            Lease::verify(service.signer.public_key().as_ref(), &audience, &cursor)
        });
        let sequence = previous.as_ref().map_or(0, |l| l.sequence);
        self.stream = Some(Subscription {
            slot,
            sequence,
            seen: 0,
        });
        self.publish(
            service,
            previous.filter(|l| l.until > now).map(|l| l.page),
            false,
        )
    }
    fn publish<P>(
        &mut self,
        service: &Service<P>,
        resume: Option<[u8; 32]>,
        renew: bool,
    ) -> Result<(), Error> {
        let Some(sub) = self.stream.as_mut() else {
            return Ok(());
        };
        sub.slot.visit(|rev, latest| {
            if sub.seen == rev && !renew {
                return Ok(());
            }
            let sequence = sub.sequence.checked_add(1).ok_or(Error::Busy)?;
            let cursor = Lease {
                sequence,
                until: self.until,
                page: latest.hash,
            }
            .issue(&service.signer, &sub.slot.audience)?;
            let stalled = self.queue.as_ref().is_some_and(|q| q.stalled());
            let frame = if !stalled && (resume == Some(latest.hash) || sub.seen == rev) {
                WorthFrame::UpToDate { cursor }
            } else if !stalled
                && sub.seen != 0
                && sub.seen + 1 == rev
                && let Some(delta) = &latest.changes
            {
                WorthFrame::Delta {
                    changes: delta.clone(),
                    cursor,
                }
            } else {
                WorthFrame::Reset {
                    page: latest.page.clone(),
                    cursor,
                }
            };
            self.queue.get_or_insert_default().live(frame)?;
            sub.seen = rev;
            sub.sequence = sequence;
            Ok(())
        })
    }
    fn prepare<P: WorthProgram>(
        &mut self,
        service: &mut Service<P>,
        waker: &Arc<Waker>,
        now: i64,
        plain: &[u8],
    ) -> Result<(), Error> {
        if !self.authenticated {
            service.active(&self.tls.identity()?.directory)?;
            self.authenticated = true;
        }
        if !self.authorized(service, now) {
            return self.finish(WorthFrame::Revoked, now);
        }
        if now >= self.until {
            return self.finish(WorthFrame::Withdraw, now);
        }
        if !service.draining {
            for frame in self.decoder.feed(plain)? {
                self.command(service, waker, now, frame)?;
                if self.closing {
                    return Ok(());
                }
            }
            if let Err(error) = self.publish(service, None, false) {
                if !self.authorized(service, now) {
                    return self.finish(WorthFrame::Revoked, now);
                }
                return Err(error);
            }
        }
        Ok(())
    }
    pub(super) fn drive<P: WorthProgram>(
        &mut self,
        service: &mut Service<P>,
        waker: &Arc<Waker>,
        now: i64,
        input: &[u8],
        out: Option<&mut dyn Write>,
        scratch: &mut [u8],
    ) -> Result<Progress, Error> {
        if (self.closing || !self.tls.ready()) && now >= self.until {
            return Err(Error::Transport);
        }
        let consumed = input.len().min(MAX_FRAME_BYTES);
        if !self.closing {
            let plain = self.tls.receive(
                input.get(..consumed).ok_or(Error::Transport)?,
                scratch,
                &service.map,
            )?;
            if self.tls.ready() {
                self.prepare(service, waker, now, &plain)?;
            }
        }
        if let Some(out) = out
            && self.tls.flush(out)?
        {
            self.started = false;
            if !self.closing && self.stream.is_some() && !self.authorized(service, now) {
                self.finish(WorthFrame::Revoked, now)?;
            }
            if let Some(bytes) = self.queue.as_mut().and_then(|q| q.take()) {
                self.tls.encrypt(&bytes)?;
                self.started = !self.tls.flush(out)?;
            }
        }
        let (mut queued_frames, mut queued_bytes) =
            self.queue.as_ref().map_or((0, 0), |q| q.queued());
        if queued_frames == 0 && self.queue.as_ref().is_some_and(|q| !q.has_credit()) {
            self.queue = None;
        }
        if self.started {
            queued_frames += 1;
            queued_bytes += self.tls.pending().len();
        }
        let wants_write =
            !self.tls.pending().is_empty() || self.queue.as_ref().is_some_and(|q| q.ready());
        let closed = (self.closing || service.draining) && !wants_write;
        Ok(Progress {
            needs_step: !closed && consumed < input.len(),
            consumed,
            queued_frames,
            queued_bytes,
            wants_write,
            closed,
        })
    }
}
fn expiry(now: i64, slot: &Slot) -> i64 {
    let until = now.saturating_add(lease::LIFETIME);
    slot.boundary.map_or(until, |t| t.min(until))
}
