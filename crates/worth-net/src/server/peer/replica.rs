//! One credit per admitted peer. A WAL loan ends before network I/O.
//! A shipment retains only scratch data or the referenced blob pins.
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

type Delivery = Result<Option<worth_query_host::ReplicaShipment>, HostError>;
enum Progress {
    AwaitingResume,
    Following(Vec<u8>),
    Reseed(ReseedReason),
    Refused(crate::ReplicaIssue),
    Stopped,
}

pub(super) struct Shipping {
    session: crate::replica::Session,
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
    preparing: Option<std::sync::mpsc::Receiver<Delivery>>,
    shipment: Option<worth_query_host::ReplicaShipment>,
    pub(super) poll: i64,
    heartbeat: i64,
    ping_outstanding: bool,
}
impl Shipping {
    pub(super) fn current(&self, principal: PrincipalId) -> bool {
        !self.session.registration.status().cancelled
            && self.principal == principal
            && self.route.current().unwrap_or(false)
    }
    pub(super) fn report(&self, issue: crate::ReplicaIssue) {
        if !self.session.registration.status().cancelled {
            self.session.registration.issue(issue);
        }
    }
    fn stop(&mut self, reason: ReseedReason) -> Result<(), Error> {
        self.session.registration.issue(match reason {
            ReseedReason::Retired => crate::ReplicaIssue::Reseeding,
            ReseedReason::Diverged => crate::ReplicaIssue::Diverged,
        });
        self.route.require_reseed(reason)?;
        self.progress = Progress::Stopped;
        if self.pending.take().is_some() {
            self.handle = self.handle.checked_add(1).ok_or(Error::Invalid)?;
        }
        self.credit = false;
        Ok(())
    }
    fn reject_receipt(&mut self, error: HostError) -> Result<(), Error> {
        let reason = if matches!(error, HostError::OutsideCoverage) {
            ReseedReason::Retired
        } else if matches!(error, HostError::ArchiveDiverged) {
            ReseedReason::Diverged
        } else {
            self.progress = Progress::Refused(crate::ReplicaIssue::source(&error));
            return Ok(());
        };
        self.stop(reason)?;
        self.progress = Progress::Reseed(reason);
        Ok(())
    }
    fn refusal(&mut self, issue: crate::ReplicaIssue) -> Result<Vec<u8>, Error> {
        self.report(issue);
        self.route.suspend()?;
        self.credit = false;
        self.shipment = None;
        self.progress = Progress::Stopped;
        self.sealed
            .control(crate::replica::REFUSED, &[issue.byte()])
    }
    fn send_control(&mut self) -> Result<Option<Vec<u8>>, Error> {
        if let Progress::Refused(issue) = self.progress {
            return self.refusal(issue).map(Some);
        }
        let Progress::Reseed(reason) = self.progress else {
            return Ok(None);
        };
        self.progress = match reason {
            ReseedReason::Retired => Progress::AwaitingResume,
            ReseedReason::Diverged => Progress::Stopped,
        };
        self.sealed.control(RESEED, &reseed_code(reason)).map(Some)
    }
    fn receive<P>(&mut self, source: ReplicaSource<'_, P>, packet: &[u8]) -> Result<(), Error> {
        let msg = self.sealed.open(packet)?;
        let opening = matches!(self.progress, Progress::AwaitingResume);
        let ack_due = self.shipment.is_none()
            && self.pending.is_some()
            && !self.credit
            && self.object.is_empty();
        match msg.kind {
            RESUME | ACK if (msg.kind == RESUME && opening) || (msg.kind == ACK && ack_due) => {
                if let Err(error) = self.route.acknowledge(&source, &msg.data, self.pending) {
                    return self.reject_receipt(error);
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
            CREDIT
                if !self.credit
                    && (!self.object.is_empty() || self.shipment.is_some())
                    && msg.data.is_empty() =>
            {
                self.credit = true
            }
            crate::replica::REFUSED => {
                self.session
                    .registration
                    .issue(crate::ReplicaIssue::parse(&msg.data)?);
                return Err(Error::Draining);
            }
            ANSWER => self.route.answer(&msg.data)?,
            PING if self.ping_outstanding && msg.data.is_empty() => self.ping_outstanding = false,
            _ => return Err(Error::Invalid),
        }
        Ok(())
    }
    // Only the reactor sees the socket, credentials, credits and queue.
    // A slow snapshot cannot occupy its turn or delay other registrations.
    fn seed<P: WorthProgram>(&mut self, service: &Service<P>) -> Result<Delivery, Error> {
        use std::sync::mpsc::{sync_channel, TryRecvError};
        if let Some(job) = &self.preparing {
            return match job.try_recv() {
                Ok(result) => {
                    self.preparing = None;
                    Ok(result)
                }
                Err(TryRecvError::Empty) => Ok(Ok(None)),
                Err(TryRecvError::Disconnected) => Err(Error::Transport),
            };
        }
        let Some(permit) = self.session.registration.prepare()? else {
            return Ok(Ok(None));
        };
        let (tx, rx) = sync_channel(1);
        let home = service.home.clone();
        let site = self.site.clone();
        let principal = self.principal;
        std::thread::Builder::new()
            .name("worth-seed".into())
            .spawn(move || {
                let result = home
                    .replica_source(site)
                    .and_then(|source| source.next(principal, &[]));
                drop(tx.send(result));
                drop(permit);
            })
            .map_err(|_| Error::Transport)?;
        self.preparing = Some(rx);
        Ok(Ok(None))
    }
    fn send<P: WorthProgram>(
        &mut self,
        service: &Service<P>,
        source: ReplicaSource<'_, P>,
        now: i64,
    ) -> Result<Option<Vec<u8>>, Error> {
        let Progress::Following(resume) = &self.progress else {
            return self.send_control();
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
            let installing = resume.is_empty();
            let next = if service.managed && installing {
                self.seed(service)?
            } else {
                source.next(self.principal, resume)
            };
            match next {
                Ok(Some(shipment)) => {
                    self.pending = Some(shipment.point());
                    self.shipment = Some(shipment);
                }
                Ok(None) if !self.ping_outstanding && now >= self.heartbeat => {
                    if !installing {
                        source.verify_tail()?;
                    }
                    self.ping_outstanding = true;
                    self.heartbeat = now.saturating_add(lease::LIFETIME / 3);
                    return self.sealed.control(PING, &[]).map(Some);
                }
                Ok(None) => return Ok(None),
                // Checkpoints can retire the captured cut during export.
                // There is no installed successor to retire on this peer.
                Err(HostError::OutsideCoverage) if installing => return Ok(None),
                Err(HostError::OutsideCoverage) => {
                    self.stop(ReseedReason::Retired)?;
                    self.progress = Progress::Reseed(ReseedReason::Retired);
                    return self.send_control();
                }
                // The receipt already matched. Local export failures cannot
                // establish a conflicting follower history.
                Err(error) => return Err(Error::Host(error)),
            }
        }
        if self.object.is_empty() {
            let shipment = self.shipment.as_mut().ok_or(Error::Invalid)?;
            let (bytes, last) = source.part(shipment)?;
            if last {
                self.shipment = None;
            }
            self.object = bytes;
            self.offset = 0;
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
            if self.shipment.is_some() {
                self.handle = self.handle.checked_add(1).ok_or(Error::Invalid)?;
            }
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
        let [HELLO, rest @ ..] = packet else {
            return Err(Error::Invalid);
        };
        let (channel, _) = rest.split_first_chunk::<32>().ok_or(Error::Invalid)?;
        let (site, registration) = service
            .sites
            .get(channel)
            .cloned()
            .ok_or(Error::Unauthorized)?;
        let mut session = registration.hold()?;
        let identity = self.tls.identity()?;
        if identity.fingerprint != lease::digest(&[site.destination_certificate()]) {
            registration.issue(crate::ReplicaIssue::Unauthorized);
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
            .map_err(|_| {
                registration.issue(crate::ReplicaIssue::Unauthorized);
                Error::Unauthorized
            })?;
        session.connected(sealed.id);
        self.shipping = Some(Box::new(Shipping {
            session,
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
            preparing: None,
            shipment: None,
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
            let output = match shipping.send(service, source, now) {
                Ok(output) => output,
                Err(Error::Host(e)) => Some(shipping.refusal(crate::ReplicaIssue::source(&e))?),
                Err(e) => return Err(e),
            };
            if let Some(bytes) = output {
                self.queue.get_or_insert_default().reply(bytes)?;
            }
        }
        Ok(())
    }
}
