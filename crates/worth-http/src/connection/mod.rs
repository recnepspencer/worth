mod http;
mod outbound;

use crate::{
    framing,
    live::Peer,
    router::Action,
    server::{Caller, Permit},
    socket,
    tls::Tls,
    wire::Encoded,
    Error, HttpLimits, WorthBin, WorthFrame, WorthHttpServer,
};
use bytes::Bytes;
use mio::Waker;
use outbound::{after, Outbound};
use std::sync::Arc;
use worth_query_decl::WorthProgram;

enum Mode {
    Http,
    Events,
    Socket(Caller),
    Closing(Option<Caller>),
}

impl Mode {
    fn authorized<P: WorthProgram>(
        &self,
        server: &WorthHttpServer<P>,
        peer: Option<&Peer>,
        now: i64,
    ) -> bool {
        let active = match self {
            Self::Socket(caller) | Self::Closing(Some(caller)) => {
                server.check_standing(caller).is_ok()
            }
            Self::Http | Self::Events | Self::Closing(None) => true,
        };
        active && peer.is_none_or(|p| p.authorized(now))
    }
}

pub(crate) struct ParkedConn {
    mode: Mode,
    pub tls: Option<Box<Tls>>,
    header: Vec<u8>,
    request: Option<Box<http::Request>>,
    decoder: socket::Decoder,
    text: bool,
    peer: Option<Peer>,
    out: Outbound,
    pub(crate) read_deadline: Option<i64>,
    pub(crate) refused: bool,
    pub(crate) discard_left: usize,
    keepalive: Option<i64>,
    pub abort: bool,
    pub deferred: zeroize::Zeroizing<Vec<u8>>,
    // Last to drop so shutdown observes released requests and live holders.
    _permit: Permit,
}

impl ParkedConn {
    pub fn new(permit: Permit, tls: Option<Box<Tls>>, deadline: i64) -> Self {
        Self {
            _permit: permit,
            tls,
            mode: Mode::Http,
            header: Vec::new(),
            request: None,
            decoder: socket::Decoder::default(),
            peer: None,
            text: false,
            out: Outbound::default(),
            read_deadline: Some(deadline),
            refused: false,
            discard_left: 0,
            keepalive: None,
            abort: false,
            deferred: zeroize::Zeroizing::default(),
        }
    }

    pub fn queued(&self) -> (usize, usize) {
        self.out.queued()
    }

    pub fn wants_write(&self) -> bool {
        !self.out.empty() || self.tls.as_ref().is_some_and(|tls| !tls.pending.is_empty())
    }

    pub fn finished(&self) -> bool {
        self.abort || matches!(self.mode, Mode::Closing(_)) && !self.wants_write()
    }

    pub fn deadline(&self) -> Option<i64> {
        [
            self.read_deadline,
            self.out.deadline,
            self.out.live_boundary(),
            self.keepalive,
            self.peer.as_ref().and_then(|peer| match self.mode {
                Mode::Closing(_) => peer.boundary(),
                Mode::Http | Mode::Events | Mode::Socket(_) => peer.until(),
            }),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub fn prepare<P: WorthProgram>(&mut self, now: i64, server: &WorthHttpServer<P>) {
        let limits = server.limits;
        if self.out.deadline.is_some_and(|at| now >= at) {
            self.abort = true;
            self.peer = None;
            return;
        }
        if matches!(self.mode, Mode::Closing(_)) {
            return;
        }
        if server.draining() && self.request.is_none() {
            // Flush checks standing before every write, including the first close byte.
            self.finish(1001, limits);
        } else if self.read_deadline.is_some_and(|at| now >= at) {
            self.abort = true;
        } else if self.peer.is_some() {
            self.deliver(now, None, limits);
        }
        if self.keepalive.is_some_and(|at| now >= at) {
            self.heartbeat(now, limits);
        }
    }

    fn heartbeat(&mut self, now: i64, limits: HttpLimits) {
        let bytes = if matches!(self.mode, Mode::Events) {
            Bytes::from_static(b": keepalive\n\n")
        } else {
            crate::wire::frame(9, &[])
        };
        if self.out.push(bytes, None, limits).is_err() {
            self.finish(1013, limits);
        } else {
            self.keepalive = Some(after(now, std::time::Duration::from_secs(30)));
        }
    }

    fn deliver(&mut self, now: i64, resume: Option<&str>, limits: HttpLimits) {
        let Some(peer) = &mut self.peer else {
            return;
        };
        match peer.poll(now, resume) {
            Ok(Some(update)) => {
                let owner = peer.clone();
                let frame = self.format(&update.frame);
                let reset = self.format(&update.reset);
                if self.out.push(frame, Some((reset, owner)), limits).is_err() {
                    self.finish(1013, limits);
                }
            }
            Ok(None) => {}
            Err(_) => self.revoke(limits),
        }
    }

    fn format(&self, e: &Encoded) -> Bytes {
        if matches!(self.mode, Mode::Events) {
            e.sse.clone()
        } else if self.text {
            e.text.clone()
        } else {
            e.binary.clone()
        }
    }

    fn revoke(&mut self, limits: HttpLimits) {
        // Once closing, only the close code may replace the drain reply.
        let notice = match self.mode {
            Mode::Socket(_) | Mode::Events => Encoded::new(&WorthFrame::Revoked)
                .ok()
                .map(|revoked| self.format(&revoked)),
            Mode::Http | Mode::Closing(_) => None,
        };
        self.read_deadline = None;
        self.keepalive = None;
        self.peer = None;
        let socket = matches!(self.mode, Mode::Socket(_) | Mode::Closing(Some(_)));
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

    fn finish(&mut self, code: u16, limits: HttpLimits) {
        self.read_deadline = None;
        self.keepalive = None;
        self.out.discard_unstarted();
        // Keep the caller until the last byte. If the queue is full,
        // flush admitted answers and then close the transport.
        if let Mode::Socket(caller) = std::mem::replace(&mut self.mode, Mode::Closing(None)) {
            self.mode = Mode::Closing(Some(caller));
            if self.out.push(socket::close(code), None, limits).is_err() {
                self.abort = self.out.empty();
            }
        }
    }

    pub(crate) fn consume<P: WorthProgram>(
        &mut self,
        server: &WorthHttpServer<P>,
        input: &mut &[u8],
        now: i64,
        waker: &Arc<Waker>,
        verified_chunk: &mut bool,
    ) {
        while (!input.is_empty() || self.verifying()) && !self.abort {
            match &self.mode {
                Mode::Closing(_) => break,
                Mode::Events => {
                    self.abort = true;
                    break;
                }
                Mode::Http => {
                    if !self.out.empty() {
                        break;
                    }
                    if let Err(e) = self.dispatch(server, input, waker, verified_chunk) {
                        self.out.control(framing::problem(&e));
                        self.refused = true;
                        self.mode = Mode::Closing(None);
                        self.request = None;
                        break;
                    }
                    if self.verifying() {
                        break;
                    }
                    if matches!(self.mode, Mode::Events | Mode::Socket(_)) {
                        self.keepalive = Some(after(now, std::time::Duration::from_secs(30)));
                        self.read_deadline = None;
                        self.deliver(now, None, server.limits);
                    } else if self.out.transferring() {
                        self.read_deadline = None;
                    } else if self.request.as_ref().is_some_and(|req| req.uploading())
                        || self.request.is_none() && self.header.is_empty()
                    {
                        self.read_deadline = Some(after(now, server.limits.read_timeout));
                    }
                }
                Mode::Socket(_) => match self.decoder.read(input) {
                    Err(Error::TooLarge) => self.finish(1009, server.limits),
                    Err(_) => self.finish(1002, server.limits),
                    Ok(None) => break,
                    Ok(Some((op, bytes))) => self.message(server, op, bytes, now, waker),
                },
            }
        }
        if matches!(self.mode, Mode::Socket(_)) {
            if self.decoder.partial() || self.tls.as_ref().is_some_and(|t| t.partial()) {
                self.read_deadline
                    .get_or_insert_with(|| after(now, server.limits.read_timeout));
            } else {
                self.read_deadline = None;
            }
        }
    }

    fn message<P: WorthProgram>(
        &mut self,
        server: &WorthHttpServer<P>,
        op: u8,
        data: Vec<u8>,
        now: i64,
        waker: &Arc<Waker>,
    ) {
        match op {
            8 => {
                self.finish(1000, server.limits);
                return;
            }
            9 => {
                if self
                    .out
                    .push(crate::wire::frame(10, &data), None, server.limits)
                    .is_err()
                {
                    self.finish(1013, server.limits);
                }
                return;
            }
            10 => return,
            _ => {}
        }
        let incoming = if op == 1 {
            serde_json::from_slice(&data).map_err(|_| Error::Invalid)
        } else {
            WorthBin::decode(&data)
        };
        let Ok(frame) = incoming else {
            self.finish(1007, server.limits);
            return;
        };
        let result = self.command(server, frame, op == 1, now, waker);
        let response = match result {
            Ok(Some(frame)) => frame,
            Ok(None) => return,
            Err(e) => WorthFrame::Answer(e.problem().1),
        };
        if let Ok(encoded) = Encoded::new(&response) {
            let bytes = if op == 1 {
                encoded.text
            } else {
                encoded.binary
            };
            if self.out.push(bytes, None, server.limits).is_err() {
                self.finish(1013, server.limits);
            }
        } else {
            self.finish(1009, server.limits);
        }
    }

    fn command<P: WorthProgram>(
        &mut self,
        server: &WorthHttpServer<P>,
        frame: WorthFrame,
        text: bool,
        now: i64,
        waker: &Arc<Waker>,
    ) -> Result<Option<WorthFrame>, Error> {
        let Mode::Socket(caller) = &self.mode else {
            return Err(Error::Invalid);
        };
        let _permit = server.admit(false)?;
        let (path, params, cursor) = match frame {
            WorthFrame::Subscribe { path, params } => (path, params, None),
            WorthFrame::Resume {
                path,
                params,
                cursor,
            } => (path, params, Some(cursor)),
            WorthFrame::Unsubscribe => {
                self.peer = None;
                self.out.discard_unstarted();
                return Ok(None);
            }
            WorthFrame::KeepAlive => return Ok(Some(WorthFrame::KeepAlive)),
            WorthFrame::Action {
                path,
                input,
                key,
                expected,
            } if !text => {
                let action = Action {
                    path,
                    input,
                    key: Some(key),
                    expected: expected.map(crate::ExpectedHead::into_cursor),
                };
                let value = server.router.write(&server.open_session(caller)?, action)?;
                return Ok(Some(WorthFrame::Answer(value)));
            }
            WorthFrame::Action { .. }
            | WorthFrame::BlobChunk(_)
            | WorthFrame::UpToDate { .. }
            | WorthFrame::Answer(_)
            | WorthFrame::Reset { .. }
            | WorthFrame::Delta { .. }
            | WorthFrame::Credit { .. }
            | WorthFrame::PageTooLarge
            | WorthFrame::Withdraw
            | WorthFrame::Ack { .. }
            | WorthFrame::Revoked => return Err(Error::Invalid),
        };
        if self.peer.is_some() {
            return Err(Error::Conflict);
        }
        self.peer = Some(server.router.subscribe(
            server.open_session(caller)?,
            &path,
            &params,
            waker,
        )?);
        self.text = text;
        self.deliver(now, cursor.as_deref(), server.limits);
        Ok(None)
    }
}
