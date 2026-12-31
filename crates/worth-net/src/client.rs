use crate::{
    lease::{self, Lease},
    tls::ALPN,
    wire,
    wire::report::{self, Delivery, ServerFrame},
    Error, Identity, ProjectionStream, ProjectionValue, WorthFrame, LIVE, MAX_FRAME_BYTES,
};
use rustls::{client::UnbufferedClientConnection, pki_types::ServerName};
use std::{collections::VecDeque, io::Write};
use worth_http::{Declares, Observed, Query, RecordLayer, WorthQuery};
use worth_query_decl::lowering::WorthObservedChannel;
use worth_query_decl::Timestamp;
use worth_query_host::ReportStatus;

/// Single-step client. Drive again on a writable edge while wants_write
/// is set, and at lease_deadline even if the transport has gone silent.
pub struct WorthNetClient<P> {
    tls: RecordLayer<UnbufferedClientConnection>,
    decoder: wire::Decoder,
    outgoing: VecDeque<Vec<u8>>,
    role: ClientRole<P>,
    cert: [u8; 32],
    verifier: Vec<u8>,
    lease: Option<Lease>,
}
impl<P> WorthNetClient<P> {
    pub fn new(
        identity: Identity,
        name: ServerName<'static>,
        verifier: Vec<u8>,
    ) -> Result<Self, Error> {
        let cert = lease::digest(&[identity.chain.first().ok_or(Error::Configuration)?]);
        let tls = UnbufferedClientConnection::new(identity.client()?, name)
            .map_err(|_| Error::Configuration)?;
        Ok(Self {
            tls: RecordLayer::new(tls),
            role: ClientRole::Idle,
            cert,
            verifier,
            lease: None,
            decoder: wire::Decoder::default(),
            outgoing: VecDeque::new(),
        })
    }
    /// Follow on a fresh mutually authenticated connection. Drive step
    /// until the source closes or the operator chooses to disconnect.
    pub fn follow(&mut self, replica: &worth_query_host::ReadReplica<P>) -> Result<(), Error> {
        if !matches!(self.role, ClientRole::Idle) || !self.outgoing.is_empty() {
            return Err(Error::Busy);
        }
        let (follower, hello) = crate::replica::Follower::new(replica)?;
        self.role = ClientRole::Replica(Box::new(follower));
        self.outgoing.push_back(hello);
        Ok(())
    }
    /// Completed evaluations at this admitted follower, before release.
    pub fn replica_executions(&self) -> u64 {
        match &self.role {
            ClientRole::Replica(f) => f.executed,
            ClientRole::Idle
            | ClientRole::Closed
            | ClientRole::Projection(_)
            | ClientRole::Reports { .. } => 0,
        }
    }
    pub fn negotiated_group(&self) -> Option<rustls::NamedGroup> {
        self.tls
            .state()
            .negotiated_key_exchange_group()
            .map(|g| g.name())
    }
    /// Drive another step to transmit the request.
    pub fn refresh_traffic_keys(&mut self) -> Result<(), Error> {
        if matches!(self.role, ClientRole::Closed) || !self.tls.ready() || self.wants_write() {
            return Err(Error::Busy);
        }
        self.tls.refresh_traffic_keys()?;
        self.tls.receive(&[], &mut [0; MAX_FRAME_BYTES])?;
        Ok(())
    }
    pub fn sequence(&self) -> Option<u64> {
        self.lease.as_ref().map(|l| l.sequence)
    }
    pub fn lease_deadline(&self) -> Option<Timestamp> {
        self.lease.as_ref().map(|l| l.until)
    }
    pub fn wants_write(&self) -> bool {
        !self.tls.pending().is_empty() || self.tls.ready() && !self.outgoing.is_empty()
    }
    fn send(&mut self, frame: WorthFrame) -> Result<(), Error> {
        if matches!(self.role, ClientRole::Closed) {
            return Err(Error::Draining);
        }
        if matches!(self.role, ClientRole::Replica(_)) {
            return Err(Error::Invalid);
        }
        if matches!(self.role, ClientRole::Reports { .. })
            && !matches!(frame, WorthFrame::Unsubscribe)
        {
            return Err(Error::Invalid);
        }
        if self.outgoing.len() >= 8 {
            return Err(Error::Busy);
        }
        self.outgoing.push_back(wire::encode(&frame)?);
        Ok(())
    }
    /// Open one authenticated report stream. Drive step until UpToDate
    /// verifies the signed lease. Reconnect before its absolute deadline.
    pub fn enroll<C: WorthObservedChannel>(&mut self) -> Result<(), Error>
    where
        P: Declares<Observed, C>,
    {
        if !matches!(self.role, ClientRole::Idle) || !self.outgoing.is_empty() {
            return Err(Error::Busy);
        }
        self.outgoing.push_back(report::enroll(C::NAME)?);
        self.role = ClientRole::Reports {
            channel: C::NAME,
            audience: report::audience(&self.cert, C::NAME),
            pending: None,
            receipt: None,
        };
        Ok(())
    }

    /// Queue a heartbeat. Consume its receipt before sending the next one.
    pub fn report<C: WorthObservedChannel>(&mut self, sequence: u64, value: &C) -> Result<(), Error>
    where
        P: Declares<Observed, C>,
    {
        let ClientRole::Reports {
            channel,
            pending,
            receipt,
            ..
        } = &mut self.role
        else {
            return Err(Error::Invalid);
        };
        if sequence == 0 || *channel != C::NAME {
            return Err(Error::Invalid);
        }
        if self.lease.is_none()
            || pending.is_some()
            || receipt.is_some()
            || !self.outgoing.is_empty()
        {
            return Err(Error::Busy);
        }
        let bytes = value.encode_report().map_err(|_| Error::Invalid)?;
        self.outgoing
            .push_back(report::report(C::NAME, sequence, &bytes)?);
        *pending = Some(sequence);
        Ok(())
    }

    pub fn take_report_status(&mut self) -> Option<(u64, ReportStatus)> {
        match &mut self.role {
            ClientRole::Reports { receipt, .. } => receipt.take().map(|p| (p.sequence, p.status)),
            ClientRole::Idle
            | ClientRole::Closed
            | ClientRole::Projection(_)
            | ClientRole::Replica(_) => None,
        }
    }

    pub fn subscribe<Q: WorthQuery>(
        &mut self,
        stream: ProjectionStream<Q>,
        resume: Option<String>,
    ) -> Result<(), Error>
    where
        P: Declares<Query, Q>,
    {
        if !matches!(self.role, ClientRole::Idle) || !self.outgoing.is_empty() {
            return Err(Error::Busy);
        }
        let path = Q::QUERY.name().to_owned();
        let audience = lease::audience(&self.cert, &path, &stream.params);
        let params = ProjectionValue::Params(stream.params.into());
        self.send(match resume {
            Some(cursor) => WorthFrame::Resume {
                path,
                params,
                cursor,
            },
            None => WorthFrame::Subscribe { path, params },
        })?;
        self.role = ClientRole::Projection(audience);
        self.credit(LIVE, 1)
    }
    pub fn credit(&mut self, stream: u32, frames: u16) -> Result<(), Error> {
        self.send(WorthFrame::Credit { stream, frames })
    }
    pub fn renew(&mut self) -> Result<(), Error> {
        if self.outgoing.len() > 6 {
            return Err(Error::Busy);
        }
        self.send(WorthFrame::KeepAlive)?;
        self.credit(LIVE, 1)
    }
    pub fn unsubscribe(&mut self) -> Result<(), Error> {
        self.send(WorthFrame::Unsubscribe)
    }
    fn withdraw(&mut self) {
        self.lease = None;
        self.role = ClientRole::Closed;
        self.outgoing.clear();
    }
    fn accept_lease(
        &mut self,
        audience: &[u8; 32],
        cursor: &str,
        now: Timestamp,
    ) -> Result<(), Error> {
        let lease = Lease::verify(&self.verifier, audience, cursor).ok_or(Error::Unauthorized)?;
        if lease.until.is_expired_at(now) || self.sequence().is_some_and(|s| s >= lease.sequence) {
            return Err(Error::Unauthorized);
        }
        self.lease = Some(lease);
        Ok(())
    }
    fn delivery(&mut self, frame: Delivery, now: Timestamp) -> Result<WorthFrame, Error> {
        match frame {
            Delivery::Reset { page, cursor } => {
                let ClientRole::Projection(audience) = self.role else {
                    return Err(Error::Invalid);
                };
                self.accept_lease(&audience, &cursor, now)?;
                Ok(WorthFrame::Reset { page, cursor })
            }
            Delivery::Delta { changes, cursor } => {
                let ClientRole::Projection(audience) = self.role else {
                    return Err(Error::Invalid);
                };
                self.accept_lease(&audience, &cursor, now)?;
                Ok(WorthFrame::Delta { changes, cursor })
            }
            Delivery::UpToDate(cursor) => {
                let audience = match self.role {
                    ClientRole::Projection(audience) => audience,
                    ClientRole::Reports { audience, .. } if self.lease.is_none() => audience,
                    ClientRole::Idle
                    | ClientRole::Closed
                    | ClientRole::Replica(_)
                    | ClientRole::Reports { .. } => return Err(Error::Invalid),
                };
                self.accept_lease(&audience, &cursor, now)?;
                Ok(WorthFrame::UpToDate { cursor })
            }
            Delivery::Payload(payload)
                if self.lease.is_some() && matches!(self.role, ClientRole::Projection(_)) =>
            {
                Ok(payload)
            }
            Delivery::PageTooLarge
                if matches!(self.role, ClientRole::Projection(_) | ClientRole::Idle) =>
            {
                self.withdraw();
                Ok(WorthFrame::PageTooLarge)
            }
            Delivery::Withdraw => {
                self.withdraw();
                Ok(WorthFrame::Withdraw)
            }
            Delivery::Revoked => {
                self.withdraw();
                Ok(WorthFrame::Revoked)
            }
            Delivery::Payload(_) | Delivery::PageTooLarge => Err(Error::Invalid),
        }
    }
    pub fn step(
        &mut self,
        input: &[u8],
        out: &mut impl Write,
        now: Timestamp,
    ) -> Result<Vec<WorthFrame>, Error> {
        if matches!(self.role, ClientRole::Closed) {
            return Err(Error::Draining);
        }
        if self
            .lease
            .as_ref()
            .is_some_and(|l| l.until.is_expired_at(now))
        {
            self.withdraw();
            return Ok(vec![WorthFrame::Withdraw]);
        }
        let result = self.exchange(input, out, now);
        if result.is_err() {
            self.withdraw();
        }
        result
    }
    fn exchange(
        &mut self,
        input: &[u8],
        out: &mut dyn Write,
        now: Timestamp,
    ) -> Result<Vec<WorthFrame>, Error> {
        let mut scratch = [0; MAX_FRAME_BYTES * 2];
        let mut frames = Vec::new();
        let mut rest = input;
        loop {
            let (chunk, tail) = rest.split_at(rest.len().min(MAX_FRAME_BYTES));
            let plain = self.tls.receive(chunk, &mut scratch)?;
            if self.tls.ready() && self.tls.state().alpn_protocol() != Some(ALPN) {
                return Err(Error::Unauthorized);
            }
            for frame in self.decoder.feed(&plain, ServerFrame::decode)? {
                if matches!(self.role, ClientRole::Closed) {
                    return Err(Error::Invalid);
                }
                match frame {
                    ServerFrame::Replica(bytes) => {
                        let ClientRole::Replica(follower) = &mut self.role else {
                            return Err(Error::Invalid);
                        };
                        let cert = self
                            .tls
                            .state()
                            .peer_certificates()
                            .and_then(|chain| chain.first())
                            .ok_or(Error::Unauthorized)?;
                        if self.outgoing.len() >= 8 {
                            return Err(Error::Busy);
                        }
                        if let Some(packet) = follower.receive(&bytes, cert)? {
                            self.outgoing.push_back(packet)
                        } else {
                            self.withdraw();
                        }
                    }
                    ServerFrame::Delivery(event) => frames.push(self.delivery(event, now)?),
                    ServerFrame::Receipt(packet) => {
                        let ClientRole::Reports {
                            pending, receipt, ..
                        } = &mut self.role
                        else {
                            return Err(Error::Invalid);
                        };
                        if *pending != Some(packet.sequence) {
                            return Err(Error::Invalid);
                        }
                        *pending = None;
                        *receipt = Some(packet);
                    }
                }
            }
            if tail.is_empty() {
                break;
            }
            rest = tail;
        }
        while !matches!(self.role, ClientRole::Closed)
            && wire::flush(&mut self.tls, out)?
            && self.tls.ready()
        {
            let Some(packet) = self.outgoing.pop_front() else {
                break;
            };
            self.tls.encrypt(&packet, &mut scratch)?;
        }
        Ok(frames)
    }
}

enum ClientRole<P> {
    Idle,
    Projection([u8; 32]),
    Replica(Box<crate::replica::Follower<P>>),
    Reports {
        channel: &'static str,
        audience: [u8; 32],
        pending: Option<u64>,
        receipt: Option<report::Packet>,
    },
    Closed,
}
