use super::ParkedConn;
use crate::{
    live::Slot, server::Caller, socket, wire::Encoded, HttpLimits, WorthFrame, WorthHttpServer,
};
use worth_query_decl::WorthProgram;
use worth_query_host::{Obligation, Timestamp};

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Via {
    Events,
    Socket,
}

pub(super) enum Mode {
    Http,
    /// A handler off the reactor owes the answer to the last request.
    Pending(Obligation),
    Live(Caller, Via),
    /// A stream keeps its caller until the last byte has left.
    Closing(Option<(Caller, Via)>),
}

impl Mode {
    pub fn caller(&self) -> Option<&Caller> {
        match self {
            Self::Live(caller, _) | Self::Closing(Some((caller, _))) => Some(caller),
            Self::Http | Self::Pending(_) | Self::Closing(None) => None,
        }
    }

    /// The gate before every write and after every turn: this connection's
    /// caller and a field transfer's caller stand, and the stream's grant
    /// has not lapsed.
    pub fn authorized<P: WorthProgram>(
        &self,
        server: &WorthHttpServer<P>,
        transfer: Option<&Caller>,
        stream: Option<&Slot>,
        now: Timestamp,
    ) -> bool {
        self.caller()
            .into_iter()
            .chain(transfer)
            .all(|caller| server.standing(caller).is_ok())
            && stream.is_none_or(|slot| slot.authorized(now))
    }
}

/// The two ways a connection stops being served.
impl ParkedConn {
    /// Its authority ended, so nothing it was promised may still leave.
    pub(super) fn revoke(&mut self, limits: HttpLimits) {
        // Once closing, only the close code may replace the drain reply.
        let notice = match self.mode {
            Mode::Live(..) => Encoded::new(&WorthFrame::Revoked)
                .ok()
                .map(|revoked| self.format(&revoked)),
            Mode::Http | Mode::Pending(_) | Mode::Closing(_) => None,
        };
        self.deadlines.close();
        self.peer = None;
        let socket = matches!(
            self.mode,
            Mode::Live(_, Via::Socket) | Mode::Closing(Some((_, Via::Socket)))
        );
        self.mode = Mode::Closing(None);
        // Purge admitted answers and any unsent close first. A started
        // frame or pending TLS record cannot be replaced on this stream.
        if !self.out.purge(&self.tls) {
            self.abort = true;
            return;
        }
        if let Some(bytes) = notice
            && self.out.push(bytes, None, limits).is_err()
        {
            self.abort = true;
            return;
        }
        if socket {
            self.abort = self.out.push(socket::close(4003), None, limits).is_err();
        }
    }

    /// It ends in good standing, after what is already queued for it.
    pub(super) fn finish(&mut self, code: u16, limits: HttpLimits) {
        self.deadlines.close();
        self.out.discard_unstarted();
        // Keep the caller until the last byte. If the queue is full,
        // flush admitted answers and then close the transport.
        if let Mode::Live(caller, via) = std::mem::replace(&mut self.mode, Mode::Closing(None)) {
            self.mode = Mode::Closing(Some((caller, via)));
            if via == Via::Socket && self.out.push(socket::close(code), None, limits).is_err() {
                self.abort = self.out.empty();
            }
        }
    }
}
