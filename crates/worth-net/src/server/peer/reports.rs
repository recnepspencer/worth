use super::{Peer, Service};
use crate::{
    lease::Lease,
    wire::{self, report},
    Error, WorthFrame,
};
use worth_http::WorthProgram;
use worth_query_host::{Error as HostError, RefusalKind, ReportConnection, Session};

// Only the local server sees these errors. A failed command closes the
// connection without sending a receipt or exposing host diagnostics.
fn refusal(error: HostError) -> Error {
    if matches!(error, HostError::ObservationCapacity) {
        Error::Busy
    } else if matches!(error, HostError::ObservationUnavailable)
        || error.spec().kind == RefusalKind::Authz
    {
        Error::Unauthorized
    } else if matches!(error, HostError::InvalidReport | HostError::Declaration(_)) {
        Error::Invalid
    } else {
        Error::Host(error)
    }
}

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
        session.branches().switch(branch).map_err(refusal)?;
        // Use the original connection deadline. Delayed handshakes and
        // buffered heartbeats cannot buy an extension by arriving late.
        let audience = report::audience(&identity.audience, name);
        let cursor = Lease {
            sequence: 1,
            until: self.until,
            page: [0; 32],
        }
        .issue(&service.signer, &audience)?;
        let bytes = wire::encode(&WorthFrame::UpToDate { cursor })?;
        let connection = enroll(&session, self.until).map_err(refusal)?;
        self.role = super::ServerPeerRole::Reports(Box::new(Reporter {
            channel,
            connection,
        }));
        self.queue.get_or_insert_default().reply(bytes)
    }

    pub(super) fn report(&mut self, name: &str, seq: u64, value: Vec<u8>) -> Result<(), Error> {
        let super::ServerPeerRole::Reports(reporter) = &self.role else {
            return Err(Error::Invalid);
        };
        if reporter.channel != name {
            return Err(Error::Invalid);
        }
        if self.started || self.queue.is_some() {
            return Err(Error::Busy);
        }
        let status = reporter.connection.report(seq, value).map_err(refusal)?;
        self.queue
            .get_or_insert_default()
            .reply(report::receipt(seq, status)?)
    }
}
