mod managed;
use crate::{
    lease::{self, Lease},
    tls::ALPN,
    wire,
    wire::report::{self, Packet},
    Error, Identity, ProjectionStream, ProjectionValue, WorthFrame, LIVE, MAX_FRAME_BYTES,
};
use rustls::{client::UnbufferedClientConnection, pki_types::ServerName};
use std::{collections::VecDeque, io::Write, marker::PhantomData};
use worth_http::{Declares, RecordLayer, WorthQuery};
use worth_query_host::{ReportStatus, Timestamp, WorthObservedChannel};

/// Single-step client. Drive again on a writable edge while wants_write
/// is set, and at lease_deadline even if the transport has gone silent.
pub struct WorthNetClient<P> {
    tls: RecordLayer<UnbufferedClientConnection>,
    decoder: wire::Decoder,
    outgoing: VecDeque<Vec<u8>>,
    follower: Option<Box<crate::replica::Follower<P>>>,
    cert: [u8; 32],
    verifier: Vec<u8>,
    config: std::sync::Arc<rustls::ClientConfig>,
    name: ServerName<'static>,
    audience: Option<[u8; 32]>,
    lease: Option<Lease>,
    channel: Option<&'static str>,
    pending_report: Option<u64>,
    receipt: Option<(u64, ReportStatus)>,
    closed: bool,
    program: PhantomData<fn() -> P>,
}
impl<P> WorthNetClient<P> {
    pub fn new(
        identity: Identity,
        name: ServerName<'static>,
        verifier: Vec<u8>,
    ) -> Result<Self, Error> {
        let cert = lease::digest(&[identity.chain.first().ok_or(Error::Configuration)?]);
        let config = identity.client()?;
        let tls = UnbufferedClientConnection::new(config.clone(), name.clone())
            .map_err(|_| Error::Configuration)?;
        Ok(Self {
            config,
            name,
            tls: RecordLayer::new(tls),
            follower: None,
            cert,
            verifier,
            audience: None,
            lease: None,
            channel: None,
            pending_report: None,
            receipt: None,
            closed: false,
            decoder: wire::Decoder::default(),
            outgoing: VecDeque::new(),
            program: PhantomData,
        })
    }
    /// Follow on a fresh mutually authenticated connection. Drive step
    /// until the source closes or the operator chooses to disconnect.
    pub fn follow(
        &mut self,
        replica: &worth_query_host::ReadReplica<P>,
    ) -> Result<crate::ReplicaRegistration, Error> {
        if self.closed || self.audience.is_some() || !self.outgoing.is_empty() {
            return Err(Error::Busy);
        }
        let registration = crate::ReplicaRegistration::default();
        let (follower, hello) = crate::replica::Follower::new(replica, registration.hold()?)?;
        self.audience = Some(replica.channel());
        self.follower = Some(Box::new(follower));
        self.outgoing.push_back(hello);
        Ok(registration)
    }
    /// Completed evaluations at this admitted follower, before release.
    pub fn replica_executions(&self) -> u64 {
        self.follower.as_ref().map_or(0, |f| f.executed)
    }
    pub fn negotiated_group(&self) -> Option<rustls::NamedGroup> {
        self.tls
            .state()
            .negotiated_key_exchange_group()
            .map(|g| g.name())
    }
    /// Drive another step to transmit the request.
    pub fn refresh_traffic_keys(&mut self) -> Result<(), Error> {
        if self.closed || !self.tls.ready() || self.wants_write() {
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
        self.lease
            .as_ref()
            .map(|l| Timestamp::from_unix_micros(l.until))
    }
    pub fn wants_write(&self) -> bool {
        !self.tls.pending().is_empty() || self.tls.ready() && !self.outgoing.is_empty()
    }
    fn send(&mut self, frame: WorthFrame) -> Result<(), Error> {
        if self.closed {
            return Err(Error::Draining);
        }
        if self.follower.is_some() {
            return Err(Error::Invalid);
        }
        if self.channel.is_some() && !matches!(frame, WorthFrame::Unsubscribe) {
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
        P: Declares<C>,
    {
        if self.closed || self.audience.is_some() || !self.outgoing.is_empty() {
            return Err(Error::Busy);
        }
        self.outgoing.push_back(report::enroll(C::NAME)?);
        self.channel = Some(C::NAME);
        self.audience = Some(report::audience(&self.cert, C::NAME));
        Ok(())
    }

    /// Queue a heartbeat. Consume its receipt before sending the next one.
    pub fn report<C: WorthObservedChannel>(&mut self, sequence: u64, value: &C) -> Result<(), Error>
    where
        P: Declares<C>,
    {
        if sequence == 0 || self.channel != Some(C::NAME) {
            return Err(Error::Invalid);
        }
        if self.lease.is_none()
            || self.pending_report.is_some()
            || self.receipt.is_some()
            || !self.outgoing.is_empty()
        {
            return Err(Error::Busy);
        }
        let bytes = value.encode_report().map_err(|_| Error::Invalid)?;
        self.outgoing
            .push_back(report::report(C::NAME, sequence, &bytes)?);
        self.pending_report = Some(sequence);
        Ok(())
    }

    pub fn take_report_status(&mut self) -> Option<(u64, ReportStatus)> {
        self.receipt.take()
    }

    pub fn subscribe<Q: WorthQuery>(
        &mut self,
        stream: ProjectionStream<Q>,
        resume: Option<String>,
    ) -> Result<(), Error>
    where
        P: Declares<Q>,
    {
        if self.audience.is_some() || !self.outgoing.is_empty() {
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
        self.audience = Some(audience);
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
        self.pending_report = None;
        self.receipt = None;
        self.follower = None;
        self.closed = true;
        self.outgoing.clear();
    }
    fn observe(&mut self, frame: &WorthFrame, now: i64) -> Result<(), Error> {
        if self.channel.is_some()
            && !matches!(frame, WorthFrame::Withdraw | WorthFrame::Revoked)
            && !(self.lease.is_none() && matches!(frame, WorthFrame::UpToDate { .. }))
        {
            return Err(Error::Invalid);
        }
        match frame {
            WorthFrame::Delta { cursor, .. }
            | WorthFrame::Reset { cursor, .. }
            | WorthFrame::UpToDate { cursor } => {
                let audience = self.audience.as_ref().ok_or(Error::Invalid)?;
                let lease =
                    Lease::verify(&self.verifier, audience, cursor).ok_or(Error::Unauthorized)?;
                if lease.until <= now || self.sequence().is_some_and(|s| s >= lease.sequence) {
                    return Err(Error::Unauthorized);
                }
                self.lease = Some(lease);
            }
            WorthFrame::PageTooLarge | WorthFrame::Withdraw | WorthFrame::Revoked => {
                self.withdraw()
            }
            WorthFrame::BlobChunk(_) | WorthFrame::Ack { .. } if self.lease.is_some() => {}
            WorthFrame::Credit { .. }
            | WorthFrame::KeepAlive
            | WorthFrame::Answer(_)
            | WorthFrame::Subscribe { .. }
            | WorthFrame::Unsubscribe
            | WorthFrame::Resume { .. }
            | WorthFrame::Action { .. }
            | WorthFrame::BlobChunk(_)
            | WorthFrame::Ack { .. } => return Err(Error::Invalid),
        }
        Ok(())
    }
    pub fn step(
        &mut self,
        input: &[u8],
        out: &mut impl Write,
        now: Timestamp,
    ) -> Result<Vec<WorthFrame>, Error> {
        if self
            .follower
            .as_ref()
            .is_some_and(|f| f.session.registration.status().cancelled)
        {
            self.withdraw();
        }
        if self.closed {
            return Err(Error::Draining);
        }
        if self
            .lease
            .as_ref()
            .is_some_and(|l| l.until <= now.unix_micros())
        {
            self.withdraw();
            return Ok(vec![WorthFrame::Withdraw]);
        }
        let result = self.exchange(input, out, now.unix_micros());
        if result.is_err() {
            self.withdraw();
        }
        result
    }
    fn exchange(
        &mut self,
        input: &[u8],
        out: &mut dyn Write,
        now: i64,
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
            for frame in self.decoder.feed(&plain)? {
                if self.closed {
                    return Err(Error::Invalid);
                }
                match frame {
                    Packet::Replica(bytes) => {
                        let follower = self.follower.as_mut().ok_or(Error::Invalid)?;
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
                    Packet::Frame(ref frame)
                        if self.follower.is_some()
                            && !matches!(frame, WorthFrame::Revoked | WorthFrame::Withdraw) =>
                    {
                        return Err(Error::Invalid)
                    }
                    Packet::Frame(frame) => {
                        self.observe(&frame, now)?;
                        frames.push(frame);
                    }
                    Packet::Receipt(seq, status) if self.pending_report == Some(seq) => {
                        self.pending_report = None;
                        self.receipt = Some((seq, status));
                    }
                    Packet::Receipt(..) | Packet::Enroll(_) | Packet::Report(..) => {
                        return Err(Error::Invalid)
                    }
                }
            }
            if tail.is_empty() {
                break;
            }
            rest = tail;
        }
        while !self.closed && wire::flush(&mut self.tls, out)? && self.tls.ready() {
            let Some(packet) = self.outgoing.pop_front() else {
                break;
            };
            self.tls.encrypt(&packet, &mut scratch)?;
        }
        Ok(frames)
    }
}
