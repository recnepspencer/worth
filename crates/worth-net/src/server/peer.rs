mod replica;
mod reports;
use super::{lease, Service};
use crate::wire::report::ClientFrame;
use crate::{
    lease::Lease, projection::Slot, queue::Queue, tls::Channel, wire, Error, Progress,
    ProjectionValue, WorthFrame, MAX_FRAME_BYTES,
};
use aws_lc_rs::signature::KeyPair;
use mio::Waker;
use reports::Reporter;
use rustls::ServerConfig;
use std::{io::Write, sync::Arc};
use worth_http::WorthProgram;
use worth_query_decl::Timestamp;

pub(crate) struct Peer {
    tls: Channel,
    decoder: wire::Decoder,
    authenticated: bool,
    role: ServerPeerRole,
    queue: Option<Box<Queue>>,
    until: Timestamp,
    closing: bool,
    started: bool,
    pub(crate) read_again: bool,
    renew: bool,
}
enum Request {
    Reports(String),
    Projection(String, ProjectionValue, Option<String>),
}
impl Peer {
    pub(super) fn new(tls: Arc<ServerConfig>, now: Timestamp) -> Result<Self, Error> {
        Ok(Self {
            tls: Channel::new(tls)?,
            decoder: wire::Decoder::default(),
            authenticated: false,
            role: ServerPeerRole::Idle,
            queue: None,
            until: now.saturating_add_duration(lease::LIFETIME),
            closing: false,
            started: false,
            read_again: false,
            renew: false,
        })
    }
    pub(crate) fn deadline(&self) -> Option<Timestamp> {
        Some(if self.read_again {
            Timestamp::MIN
        } else {
            match &self.role {
                // A parked socket must not leave an expired deadline spinning
                // the shared reactor while it waits for its next writable edge.
                ServerPeerRole::Shipping(_) if self.started || self.queue.is_some() => self.until,
                ServerPeerRole::Shipping(s) => {
                    s.deadline().map_or(self.until, |at| at.min(self.until))
                }
                ServerPeerRole::Stream(slot) => slot
                    .wake_deadline()
                    .map_or(self.until, |at| at.min(self.until)),
                ServerPeerRole::Idle | ServerPeerRole::Reports(_) => self.until,
            }
        })
    }
    /// How long the peer may stay quiet from `now`: one lease, or less when
    /// its audience changes at `boundary` or its credential expires first.
    fn lease(&self, now: Timestamp, boundary: Option<Timestamp>) -> Result<Timestamp, Error> {
        let expires_at = self.tls.identity()?.caller.expires_at;
        let until = now.saturating_add_duration(lease::LIFETIME);
        Ok(boundary.into_iter().chain(expires_at).fold(until, Ord::min))
    }
    pub(super) fn blob(&mut self, stream: u32, data: &[u8], limit: usize) -> Result<(), Error> {
        if !matches!(self.role, ServerPeerRole::Stream(_)) || self.closing {
            return Err(Error::Unauthorized);
        }
        self.queue.get_or_insert_default().blob(stream, data, limit)
    }
    fn finish(&mut self, frame: WorthFrame, now: Timestamp) -> Result<(), Error> {
        self.role = ServerPeerRole::Idle;
        self.renew = false;
        self.queue.get_or_insert_default().terminal(frame)?;
        // Rustls has already spent the record number once encryption starts.
        // Never release stale ciphertext or skip a record on a surviving TLS stream.
        if self.started {
            return Err(Error::Unauthorized);
        }
        self.closing = true;
        self.until = now.saturating_add_duration(lease::LIFETIME);
        Ok(())
    }
    fn deny<P: WorthProgram>(&mut self, service: &Service<P>, now: Timestamp) -> Result<(), Error> {
        let withdrawn = matches!(&self.role, ServerPeerRole::Stream(slot) if slot.withdrawn())
            && self
                .tls
                .identity()
                .and_then(|id| service.active(&id.caller, now))
                .is_ok();
        self.finish(
            if withdrawn {
                WorthFrame::Withdraw
            } else {
                WorthFrame::Revoked
            },
            now,
        )
    }
    fn authorized<P: WorthProgram>(
        &self,
        service: &Service<P>,
        now: Timestamp,
    ) -> Result<bool, Error> {
        let principal = match service.active(&self.tls.identity()?.caller, now) {
            Ok(id) => id,
            Err(Error::Unauthorized) => return Ok(false),
            Err(error) => return Err(error),
        };
        Ok(match &self.role {
            ServerPeerRole::Idle => true,
            ServerPeerRole::Shipping(s) => s.current(principal),
            ServerPeerRole::Reports(r) => r.connection.is_current()?,
            ServerPeerRole::Stream(slot) => {
                slot.stream.boundary.is_none_or(|t| !t.is_expired_at(now)) && slot.authorized()
            }
        })
    }
    fn command<P: WorthProgram>(
        &mut self,
        service: &mut Service<P>,
        waker: &Arc<Waker>,
        now: Timestamp,
        packet: ClientFrame,
    ) -> Result<(), Error> {
        let (path, params, resume) = match packet {
            ClientFrame::Replica(bytes) => {
                return self.replica_command(service, waker, now, &bytes)
            }
            _ if matches!(self.role, ServerPeerRole::Shipping(_)) => return Err(Error::Invalid),
            ClientFrame::Enroll(name) => {
                return self.subscribe(service, waker, now, Request::Reports(name))
            }
            ClientFrame::Report(name, seq, value) => return self.report(&name, seq, value),
            ClientFrame::Unsubscribe => return self.finish(WorthFrame::Withdraw, now),
            _ if matches!(self.role, ServerPeerRole::Reports(_)) => return Err(Error::Invalid),
            ClientFrame::Subscribe { path, params } => (path, params, None),
            ClientFrame::Resume {
                path,
                params,
                cursor,
            } => (path, params, Some(cursor)),
            ClientFrame::Credit { stream, frames } => {
                return self.queue.get_or_insert_default().grant(
                    stream,
                    frames,
                    service.policy.credited_streams,
                )
            }
            ClientFrame::KeepAlive => {
                let ServerPeerRole::Stream(slot) = &self.role else {
                    return Err(Error::Invalid);
                };
                self.until = self.lease(now, slot.stream.boundary)?;
                self.renew = true;
                return Ok(());
            }
        };
        self.subscribe(
            service,
            waker,
            now,
            Request::Projection(path, params, resume),
        )
    }
    fn subscribe<P: WorthProgram>(
        &mut self,
        service: &mut Service<P>,
        waker: &Arc<Waker>,
        now: Timestamp,
        request: Request,
    ) -> Result<(), Error> {
        if !matches!(self.role, ServerPeerRole::Idle) {
            return Err(Error::Invalid);
        }
        let identity = self.tls.identity()?;
        let session = service.open_session(&identity.caller, now)?;
        let (path, params, resume) = match request {
            Request::Reports(name) => return self.enroll(service, session, &name),
            Request::Projection(path, ProjectionValue::Params(params), resume) => {
                (path, params, resume)
            }
            Request::Projection(..) => return Err(Error::Invalid),
        };
        let audience = lease::audience(&identity.audience, &path, &params);
        let mut slot = service.routes.join(session, &path, &params, waker)?;
        self.until = self.lease(now, slot.stream.boundary)?;
        let previous = resume.and_then(|cursor| {
            Lease::verify(service.signer.public_key().as_ref(), &audience, &cursor)
        });
        self.tls.subscribed(audience);
        slot.stream.sequence = previous.as_ref().map_or(0, |l| l.sequence);
        slot.stream.resume = previous
            .filter(|l| !l.until.is_expired_at(now))
            .map(|l| Box::new(l.page));
        self.role = ServerPeerRole::Stream(slot);
        Ok(())
    }
    fn publish<P: worth_query_decl::lowering::ProgramScope>(
        &mut self,
        service: &Service<P>,
    ) -> Result<(), Error> {
        let ServerPeerRole::Stream(slot) = &mut self.role else {
            return Ok(());
        };
        let stalled = self.queue.as_ref().is_some_and(|q| q.stalled());
        // The queued cursor may expire before a renewed lease. Replace
        // the entire unsent live frame with one freshly signed snapshot.
        let latest = slot.evaluate(self.renew && stalled)?;
        if slot.wake_deadline().is_some() {
            return Ok(());
        }
        let renew = std::mem::take(&mut self.renew);
        if latest.is_none() && !renew {
            return Ok(());
        }
        let page = slot.stream.hash.ok_or(Error::Invalid)?;
        let previous = slot.stream.sequence;
        let sequence = previous.checked_add(1).ok_or(Error::Busy)?;
        let cursor = Lease {
            sequence,
            until: self.until,
            page,
        }
        .issue(&service.signer, &self.tls.identity()?.audience)?;
        let queue = self.queue.get_or_insert_default();
        if renew {
            queue.ack(previous)?;
        }
        let current = slot.stream.resume.take().as_deref() == Some(&page);
        if let Some(latest) = latest
            && !current
        {
            if !stalled && let Some(changes) = latest.changes {
                match queue.live(WorthFrame::Delta {
                    changes,
                    cursor: cursor.clone(),
                }) {
                    Ok(()) => {
                        slot.stream.sequence = sequence;
                        return Ok(());
                    }
                    Err(Error::Edge(worth_http::Error::TooLarge)) => {}
                    Err(e) => return Err(e),
                }
            }
            queue.live(WorthFrame::Reset {
                page: latest.page,
                cursor,
            })?;
        } else {
            queue.live(WorthFrame::UpToDate { cursor })?;
        }
        slot.stream.sequence = sequence;
        Ok(())
    }
    fn prepare<P: WorthProgram>(
        &mut self,
        service: &mut Service<P>,
        waker: &Arc<Waker>,
        now: Timestamp,
        plain: &[u8],
    ) -> Result<(), Error> {
        if !self.authenticated {
            let caller = &self.tls.identity()?.caller;
            service.active(caller, now)?;
            // The handshake's deadline predates the credential.
            self.until = caller.expires_at.map_or(self.until, |t| t.min(self.until));
            self.authenticated = true;
        }
        if !self.authorized(service, now)? {
            return self.deny(service, now);
        }
        if self.until.is_expired_at(now) {
            return self.finish(WorthFrame::Withdraw, now);
        }
        if !service.draining {
            for frame in self.decoder.feed(plain, ClientFrame::decode)? {
                self.command(service, waker, now, frame)?;
                if self.closing {
                    return Ok(());
                }
            }
            self.ship(service, now)?;
            if let Err(error) = self.publish(service) {
                if matches!(error, Error::Edge(worth_http::Error::TooLarge)) {
                    return self.finish(WorthFrame::PageTooLarge, now);
                }
                if !self.authorized(service, now)? {
                    return self.deny(service, now);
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
        now: Timestamp,
        input: &[u8],
        out: Option<&mut dyn Write>,
        scratch: &mut [u8],
    ) -> Result<Progress, Error> {
        if (self.closing || !self.tls.ready()) && self.until.is_expired_at(now) {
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
            if !self.closing
                && !matches!(self.role, ServerPeerRole::Idle)
                && !self.authorized(service, now)?
            {
                self.deny(service, now)?;
            }
            // A pending evaluation still owes the renewal. Keep its
            // credit for the fresh cursor, even if the old frame is ready.
            if !self.renew
                && let Some(bytes) = self.queue.as_mut().and_then(|q| q.take())
            {
                self.tls.encrypt(&bytes)?;
                self.started = !self.tls.flush(out)?;
            }
        }
        let worth_http::RecordStats {
            frames: mut queued_frames,
            bytes: mut queued_bytes,
        } = self.queue.as_ref().map(|q| q.queued()).unwrap_or_default();
        if queued_frames == 0 && self.queue.as_ref().is_some_and(|q| !q.has_credit()) {
            self.queue = None;
        }
        if self.started {
            queued_frames += 1;
            queued_bytes += self.tls.pending().len();
        }
        let wants_write = !self.tls.pending().is_empty()
            || (!self.renew && self.queue.as_ref().is_some_and(|q| q.ready()));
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

enum ServerPeerRole {
    Idle,
    Stream(Slot),
    Reports(Box<Reporter>),
    Shipping(Box<replica::Shipping>),
}
