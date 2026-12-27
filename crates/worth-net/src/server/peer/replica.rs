//! One staged object and one credit per admitted peer. All object
//! loans are gone before the first byte waits on a socket.
use super::{Peer, Service};
use crate::{
    lease,
    replica::{challenge, handshake, ReplicaTag, Sealed, CHUNK},
    Error,
};
use mio::Waker;
use std::sync::Arc;
use std::time::Duration;
use worth_http::WorthProgram;
use worth_query_host::{
    PrincipalId, ReplicaConnection, ReplicaPoint, ReplicaSite, ReplicaSource, Timestamp,
};

/// How long a base the store could not cut yet waits to be asked for again.
const BASE_RETRY: Duration = Duration::from_millis(250);

fn next_ping(now: Timestamp) -> Timestamp {
    now.saturating_add_duration(lease::LIFETIME / 3)
}

pub(super) struct Shipping {
    sealed: Sealed,
    site: ReplicaSite,
    principal: PrincipalId,
    route: ReplicaConnection,
    resume: Option<Vec<u8>>,
    pending: Option<ReplicaPoint>,
    handle: u64,
    object: Vec<u8>,
    offset: usize,
    credit: bool,
    retired: bool,
    /// Something may still be owed though nothing new will wake the socket.
    owed: bool,
    /// When to ask again for a base the store could not cut.
    retry: Option<Timestamp>,
    /// When to ping next; `None` while a ping awaits its answer.
    heartbeat: Option<Timestamp>,
}
impl Shipping {
    pub(super) fn current(&self, principal: PrincipalId) -> bool {
        self.principal == principal && self.route.current().unwrap_or(false)
    }
    /// When a socket free to write next owes something with no wake: at
    /// once for what it left behind, else at its retry or heartbeat.
    pub(super) fn deadline(&self) -> Option<Timestamp> {
        if self.owed {
            return Some(Timestamp::MIN);
        }
        let idle = self.credit && self.pending.is_none() && self.resume.is_some();
        self.retry.or(self.heartbeat.filter(|_| idle))
    }
    fn receive<P>(
        &mut self,
        source: ReplicaSource<'_, P>,
        packet: &[u8],
        now: Timestamp,
    ) -> Result<(), Error> {
        if self.retired {
            return Err(Error::Invalid);
        }
        let msg = self.sealed.open(packet)?;
        match msg.kind {
            ReplicaTag::Resume | ReplicaTag::Ack
                if (msg.kind == ReplicaTag::Resume && self.resume.is_none())
                    || (msg.kind == ReplicaTag::Ack
                        && self.pending.is_some()
                        && !self.credit
                        && self.object.is_empty()) =>
            {
                match self.route.acknowledge(&source, &msg.data, self.pending) {
                    Ok(()) => {}
                    Err(worth_query_host::Error::Store(error))
                        if *error == worth_query_host::StoreError::OutsideCoverage =>
                    {
                        self.retired = true
                    }
                    Err(_) => return Err(Error::Unauthorized),
                }
                if self.pending.take().is_some() {
                    self.handle = self.handle.checked_add(1).ok_or(Error::Invalid)?;
                }
                self.resume = Some(msg.data);
                self.credit = true;
            }
            ReplicaTag::Credit
                if !self.credit && !self.object.is_empty() && msg.data.is_empty() =>
            {
                self.credit = true
            }
            ReplicaTag::Answer => self.route.answer(&msg.data)?,
            ReplicaTag::Ping if self.heartbeat.is_none() && msg.data.is_empty() => {
                self.heartbeat = Some(next_ping(now))
            }
            ReplicaTag::Hello
            | ReplicaTag::Welcome
            | ReplicaTag::Resume
            | ReplicaTag::Data
            | ReplicaTag::Credit
            | ReplicaTag::Ack
            | ReplicaTag::Read
            | ReplicaTag::Reseed
            | ReplicaTag::Ping => return Err(Error::Invalid),
        }
        Ok(())
    }
    fn send<P>(
        &mut self,
        source: ReplicaSource<'_, P>,
        now: Timestamp,
    ) -> Result<Option<Vec<u8>>, Error> {
        self.retry = None;
        let Some(resume) = &self.resume else {
            return Ok(None);
        };
        if self.retired {
            self.resume = None;
            return self.sealed.control(ReplicaTag::Reseed, &[]).map(Some);
        }
        // An unacknowledged extension can advance the follower past the grant.
        if self.pending.is_none()
            && let Some(request) = self.route.take_request()?
        {
            return self.sealed.control(ReplicaTag::Read, &request).map(Some);
        }
        if !self.credit {
            return Ok(None);
        }
        if self.pending.is_none() {
            match self.route.next(&source, resume) {
                Ok(Some((point, bytes))) => {
                    self.pending = Some(point);
                    self.object = bytes;
                    self.offset = 0;
                }
                Ok(None) if self.heartbeat.is_some_and(|at| at.is_expired_at(now)) => {
                    self.heartbeat = None;
                    return self.sealed.control(ReplicaTag::Ping, &[]).map(Some);
                }
                Ok(None) => return Ok(None),
                Err(worth_query_host::Error::Store(error))
                    if *error == worth_query_host::StoreError::OutsideCoverage =>
                {
                    if resume.is_empty() {
                        self.retry = Some(now.saturating_add_duration(BASE_RETRY));
                        return Ok(None);
                    }
                    self.resume = None;
                    self.retired = true;
                    return self.sealed.control(ReplicaTag::Reseed, &[]).map(Some);
                }
                Err(_) => return Err(Error::Invalid),
            }
        }
        let end = (self.offset + CHUNK).min(self.object.len());
        let last = end == self.object.len();
        let chunk = self.object.get(self.offset..end).ok_or(Error::Invalid)?;
        let frame = self
            .sealed
            .seal(ReplicaTag::Data, self.handle, self.offset, last, chunk)?;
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
        now: Timestamp,
        packet: &[u8],
    ) -> Result<(), Error> {
        if matches!(
            self.role,
            super::ServerPeerRole::Stream { .. } | super::ServerPeerRole::Reports(_)
        ) {
            return Err(Error::Invalid);
        }
        if let super::ServerPeerRole::Shipping(shipping) = &mut self.role {
            let source = service.home.replica_source(shipping.site.clone())?;
            shipping.receive(source, packet, now)?;
            self.until = self.lease(now, None)?;
            return Ok(());
        }
        if self.queue.is_some() {
            return Err(Error::Invalid);
        }
        let site = service.site.clone().ok_or(Error::Unauthorized)?;
        let identity = self.tls.identity()?;
        if identity.audience != lease::digest(&[site.destination_certificate()]) {
            return Err(Error::Unauthorized);
        }
        let principal = service.active(&identity.caller, now)?;
        let source = service.home.replica_source(site.clone())?;
        let channel = source.channel();
        let client = challenge(packet, ReplicaTag::Hello, &channel)?;
        let server = site.challenge()?;
        let sealed = Sealed::new(&site, channel, client, server, true)?;
        let wake = waker.clone();
        let route = source
            .connect(principal, sealed.id, move || drop(wake.wake()))
            .map_err(|_| Error::Unauthorized)?;
        self.role = super::ServerPeerRole::Shipping(Box::new(Shipping {
            sealed,
            site,
            principal,
            route,
            resume: None,
            pending: None,
            handle: 1,
            object: Vec::new(),
            offset: 0,
            credit: false,
            retired: false,
            owed: false,
            retry: None,
            heartbeat: Some(next_ping(now)),
        }));
        self.queue
            .get_or_insert_default()
            .reply(handshake(ReplicaTag::Welcome, &channel, &server)?)
    }
    pub(super) fn ship<P: WorthProgram>(
        &mut self,
        service: &Service<P>,
        now: Timestamp,
    ) -> Result<(), Error> {
        if let super::ServerPeerRole::Shipping(shipping) = &mut self.role {
            // A frame still leaving holds the next back until it is gone.
            shipping.owed = self.started || self.queue.is_some();
            if shipping.owed {
                return Ok(());
            }
            let source = service.home.replica_source(shipping.site.clone())?;
            if let Some(bytes) = shipping.send(source, now)? {
                self.queue.get_or_insert_default().reply(bytes)?;
                shipping.owed = true;
            }
        }
        Ok(())
    }
}
