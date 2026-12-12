use super::{Peer, Service};
use crate::{
    lease::Lease,
    wire::{self, report},
    Error, WorthFrame,
};
use worth_http::WorthProgram;
use worth_query_host::{ReportConnection, Session, Timestamp};

pub(super) struct Reporter {
    channel: &'static str,
    pub(super) connection: ReportConnection,
}

impl Peer {
    pub(super) fn enroll<P: WorthProgram>(
        &mut self,
        service: &Service<P>,
        session: Session<P>,
        name: &str,
    ) -> Result<(), Error> {
        if self.queue.is_some() {
            return Err(Error::Invalid);
        }
        let identity = self.tls.identity()?;
        let (&channel, &(branch, enroll)) = service
            .channels
            .get_key_value(name)
            .ok_or(Error::Unauthorized)?;
        session
            .branches()
            .switch(branch)
            .map_err(|_| Error::Unauthorized)?;
        // Use the original connection deadline. Delayed handshakes and
        // buffered heartbeats cannot buy an extension by arriving late.
        let audience = report::audience(&identity.fingerprint, name);
        let cursor = Lease {
            sequence: 1,
            until: self.until,
            page: [0; 32],
        }
        .issue(&service.signer, &audience)?;
        let bytes = wire::encode(&WorthFrame::UpToDate { cursor })?;
        let connection = enroll(&session, Timestamp::from_unix_micros(self.until))
            .map_err(|_| Error::Unauthorized)?;
        self.reporter = Some(Box::new(Reporter {
            channel,
            connection,
        }));
        self.queue.get_or_insert_default().reply(bytes)
    }

    pub(super) fn report(&mut self, name: &str, seq: u64, value: Vec<u8>) -> Result<(), Error> {
        let reporter = self
            .reporter
            .as_ref()
            .filter(|r| r.channel == name)
            .ok_or(Error::Invalid)?;
        if self.started || self.queue.is_some() {
            return Err(Error::Busy);
        }
        let status = reporter
            .connection
            .report(seq, value)
            .map_err(|_| Error::Unauthorized)?;
        self.queue
            .get_or_insert_default()
            .reply(report::receipt(seq, status)?)
    }
}
