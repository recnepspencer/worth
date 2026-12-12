//! One staged object and one credit per admitted peer. The source cursor
//! and every object loan are gone before the first byte waits on a socket.
use super::{Peer, Service};
use crate::{
    lease,
    replica::{
        challenge, handshake, reseed_code, reseed_reason, Sealed, ACK, ANSWER, CHUNK, CREDIT, DATA,
        HELLO, PING, READ, RESEED, RESUME, WELCOME,
    },
    Error,
};
use mio::Waker;
use std::sync::Arc;
use worth_http::WorthProgram;
use worth_query_host::{
    Error as HostError, PrincipalId, ReplicaConnection, ReplicaPoint, ReplicaSite, ReplicaSource,
    ReseedReason,
};

enum Progress {
    AwaitingResume,
    Following(Vec<u8>),
    Reseed(ReseedReason),
    Stopped,
}

pub(super) struct Shipping {
    sealed: Sealed,
    site: ReplicaSite,
    principal: PrincipalId,
    route: ReplicaConnection,
    progress: Progress,
    pending: Option<ReplicaPoint>,
    handle: u64,
    object: Vec<u8>,
    offset: usize,
    credit: bool,
    pub(super) poll: i64,
    heartbeat: i64,
    ping_outstanding: bool,
}
impl Shipping {
    pub(super) fn current(&self, principal: PrincipalId) -> bool {
        self.principal == principal && self.route.current().unwrap_or(false)
    }
    fn stop(&mut self, reason: ReseedReason) -> Result<(), Error> {
        self.route.require_reseed(reason)?;
        self.progress = Progress::Stopped;
        self.pending = None;
        self.credit = false;
        Ok(())
    }
    fn refuse(&mut self, error: HostError) -> Result<(), Error> {
        let reason = if matches!(error, HostError::OutsideCoverage) {
            ReseedReason::Retired
        } else if matches!(error, HostError::ArchiveDiverged) {
            ReseedReason::Diverged
        } else {
            return Err(Error::Unauthorized);
        };
        self.stop(reason)?;
        self.progress = Progress::Reseed(reason);
        Ok(())
    }
    fn send_reseed(&mut self) -> Result<Option<Vec<u8>>, Error> {
        let Progress::Reseed(reason) = self.progress else {
            return Ok(None);
        };
        self.progress = Progress::Stopped;
        self.sealed.control(RESEED, &reseed_code(reason)).map(Some)
    }
    fn receive<P>(&mut self, source: ReplicaSource<'_, P>, packet: &[u8]) -> Result<(), Error> {
        let msg = self.sealed.open(packet)?;
        let opening = matches!(self.progress, Progress::AwaitingResume);
        let ack_due = self.pending.is_some() && !self.credit && self.object.is_empty();
        match msg.kind {
            RESUME | ACK if (msg.kind == RESUME && opening) || (msg.kind == ACK && ack_due) => {
                if let Err(error) = self.route.acknowledge(&source, &msg.data, self.pending) {
                    return self.refuse(error);
                }
                self.progress = Progress::Following(msg.data);
                if self.pending.take().is_some() {
                    self.handle = self.handle.checked_add(1).ok_or(Error::Invalid)?;
                }
                self.credit = true;
            }
            RESEED if opening || ack_due => {
                self.stop(reseed_reason(&msg.data)?)?;
            }
            CREDIT if !self.credit && !self.object.is_empty() && msg.data.is_empty() => {
                self.credit = true
            }
            ANSWER => self.route.answer(&msg.data)?,
            PING if self.ping_outstanding && msg.data.is_empty() => self.ping_outstanding = false,
            _ => return Err(Error::Invalid),
        }
        Ok(())
    }
    fn send<P>(
        &mut self,
        source: ReplicaSource<'_, P>,
        now: i64,
    ) -> Result<Option<Vec<u8>>, Error> {
        let Progress::Following(resume) = &self.progress else {
            return self.send_reseed();
        };
        // An unacknowledged extension can advance the follower past the grant.
        if self.pending.is_none()
            && let Some(request) = self.route.take_request()?
        {
            return self.sealed.control(READ, &request).map(Some);
        }
        if !self.credit {
            return Ok(None);
        }
        if self.pending.is_none() {
            match source.next(self.principal, resume) {
                Ok(Some((point, bytes))) => {
                    self.pending = Some(point);
                    self.object = bytes;
                    self.offset = 0;
                }
                Ok(None) if !self.ping_outstanding && now >= self.heartbeat => {
                    self.ping_outstanding = true;
                    self.heartbeat = now.saturating_add(lease::LIFETIME / 3);
                    return self.sealed.control(PING, &[]).map(Some);
                }
                Ok(None) => return Ok(None),
                Err(error) => {
                    self.refuse(error)?;
                    return self.send_reseed();
                }
            }
        }
        let end = (self.offset + CHUNK).min(self.object.len());
        let last = end == self.object.len();
        let chunk = self.object.get(self.offset..end).ok_or(Error::Invalid)?;
        let frame = self
            .sealed
            .seal(DATA, self.handle, self.offset, last, chunk)?;
        self.offset = end;
        if last {
            self.object = Vec::new();
        }
        self.credit = false;
        Ok(Some(frame))
    }
}
impl Peer {
    pub(super) fn replica_command<P: WorthProgram>(
        &mut self,
        service: &Service<P>,
        waker: &Arc<Waker>,
        now: i64,
        packet: &[u8],
    ) -> Result<(), Error> {
        if self.stream.is_some() || self.reporter.is_some() {
            return Err(Error::Invalid);
        }
        if let Some(shipping) = &mut self.shipping {
            let source = service.home.replica_source(shipping.site.clone())?;
            shipping.receive(source, packet)?;
            self.until = now.saturating_add(lease::LIFETIME);
            return Ok(());
        }
        if self.queue.is_some() {
            return Err(Error::Invalid);
        }
        let site = service.site.clone().ok_or(Error::Unauthorized)?;
        let identity = self.tls.identity()?;
        if identity.fingerprint != lease::digest(&[site.destination_certificate()]) {
            return Err(Error::Unauthorized);
        }
        let principal = service.active(&identity.directory)?;
        let source = service.home.replica_source(site.clone())?;
        let channel = source.channel();
        let client = challenge(packet, HELLO, &channel)?;
        let server = site.challenge()?;
        let sealed = Sealed::new(&site, channel, client, server, true)?;
        let wake = waker.clone();
        let route = source
            .connect(principal, sealed.id, move || drop(wake.wake()))
            .map_err(|_| Error::Unauthorized)?;
        self.shipping = Some(Box::new(Shipping {
            sealed,
            site,
            principal,
            route,
            progress: Progress::AwaitingResume,
            pending: None,
            handle: 1,
            object: Vec::new(),
            offset: 0,
            credit: false,
            ping_outstanding: false,
            poll: now,
            heartbeat: now.saturating_add(lease::LIFETIME / 3),
        }));
        self.queue
            .get_or_insert_default()
            .reply(handshake(WELCOME, &channel, &server)?)
    }
    pub(super) fn ship<P: WorthProgram>(
        &mut self,
        service: &Service<P>,
        now: i64,
    ) -> Result<(), Error> {
        if let Some(shipping) = &mut self.shipping {
            // A parked socket must not leave an expired deadline spinning
            // the shared reactor while it waits for its next writable edge.
            shipping.poll = now.saturating_add(250_000);
            if self.started || self.queue.is_some() {
                return Ok(());
            }
            let source = service.home.replica_source(shipping.site.clone())?;
            if let Some(bytes) = shipping.send(source, now)? {
                self.queue.get_or_insert_default().reply(bytes)?;
            }
        }
        Ok(())
    }
}
