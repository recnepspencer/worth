mod deadlines;
mod http;
mod mode;
mod outbound;

use crate::{
    framing,
    live::{Alarm, Peer},
    pending::Waiting,
    router::Action,
    server::{Caller, Permit},
    socket,
    tls::Tls,
    wire::Encoded,
    Error, HttpLimits, WorthBin, WorthFrame, WorthHttpServer,
};
use bytes::Bytes;
use deadlines::ConnDeadlines;
use mode::{Mode, Via};
use outbound::Outbound;
use std::sync::Arc;
use worth_query_decl::{Timestamp, WorthProgram};

/// What the connections of one reactor have in common.
pub(crate) struct Shared {
    /// Raised when a live query has news for any of them.
    pub live: Arc<Alarm>,
    pub waiting: Waiting,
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
    deadlines: ConnDeadlines,
    pub abort: bool,
    pub deferred: zeroize::Zeroizing<Vec<u8>>,
    // Last to drop so shutdown observes released requests and live holders.
    _permit: Permit,
}

impl ParkedConn {
    pub fn new(permit: Permit, tls: Option<Box<Tls>>, now: Timestamp, limits: HttpLimits) -> Self {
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
            deadlines: ConnDeadlines::new(now, limits.read_timeout),
            abort: false,
            deferred: zeroize::Zeroizing::default(),
        }
    }

    pub fn queued(&self) -> crate::RecordStats {
        self.out.queued()
    }

    pub fn wants_write(&self) -> bool {
        !self.out.empty() || self.tls.as_ref().is_some_and(|tls| !tls.pending.is_empty())
    }

    pub fn finished(&self) -> bool {
        self.abort || matches!(self.mode, Mode::Closing(_)) && !self.wants_write()
    }

    /// Whether an answer is due from a handler off the reactor.
    pub fn pending(&self) -> bool {
        matches!(self.mode, Mode::Pending(_))
    }

    /// An unanswered request expires with `Waiting::next_wake` instead.
    pub fn deadline<P: WorthProgram>(
        &self,
        now: Timestamp,
        waiting: &Waiting,
        server: &WorthHttpServer<P>,
    ) -> Option<Timestamp> {
        let owed = match &self.mode {
            Mode::Pending(pending) => (!matches!(waiting.answer(pending), Ok(None))).then_some(now),
            Mode::Closing(_) => self.peer.as_ref().and_then(|peer| peer.slot().boundary()),
            Mode::Http | Mode::Live(..) => self.peer.as_ref().and_then(|peer| peer.until(now)),
        };
        [
            self.deadlines.next(),
            self.out.boundary(server, now),
            self.mode.caller().and_then(Caller::expires_at),
            self.mode
                .caller()
                .and_then(|caller| server.standing_deadline(caller, now)),
            owed,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub fn prepare<P: WorthProgram>(
        &mut self,
        now: Timestamp,
        server: &WorthHttpServer<P>,
        waiting: &Waiting,
    ) {
        let limits = server.limits;
        if self.deadlines.write_passed(now) {
            self.abort = true;
            self.peer = None;
            return;
        }
        self.collect(now, waiting, limits);
        if self.pending() || matches!(self.mode, Mode::Closing(_)) {
            return;
        }
        if server.draining() && self.request.is_none() {
            // Flush checks standing before every write, including the first close byte.
            self.finish(1001, limits);
        } else if self.deadlines.read_passed(now) {
            self.abort = true;
        } else if self.peer.is_some() {
            self.deliver(now, None, limits);
        }
        if self.deadlines.keepalive_passed(now) {
            self.heartbeat(now, limits);
        }
        // Flush fences every write, but a turn may have nothing to write.
        if !self.abort && !self.mode.authorized(server, None, None, now) {
            self.revoke(limits);
        }
    }

    /// Queue the answer this connection waited for, if it has come.
    fn collect(&mut self, now: Timestamp, waiting: &Waiting, limits: HttpLimits) {
        let Mode::Pending(pending) = &self.mode else {
            return;
        };
        match waiting.answer(pending) {
            Ok(None) => {}
            Ok(Some(answer)) => {
                self.out.control(answer.bytes.clone());
                if answer.close {
                    self.mode = Mode::Closing(None);
                } else {
                    self.mode = Mode::Http;
                    self.deadlines.restart_read(now, limits.read_timeout);
                }
            }
            Err(_) => self.abort = true,
        }
    }

    fn heartbeat(&mut self, now: Timestamp, limits: HttpLimits) {
        let bytes = if matches!(self.mode, Mode::Live(_, Via::Events)) {
            Bytes::from_static(b": keepalive\n\n")
        } else {
            crate::wire::frame(9, &[])
        };
        if self.out.push(bytes, None, limits).is_err() {
            self.finish(1013, limits);
        } else {
            self.deadlines
                .restart_keepalive(now, limits.keepalive_timeout);
        }
    }

    fn deliver(&mut self, now: Timestamp, resume: Option<&str>, limits: HttpLimits) {
        let Some(peer) = &mut self.peer else {
            return;
        };
        match peer.poll(now, resume) {
            Ok(Some(update)) => {
                let owner = peer.slot().clone();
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
        if matches!(self.mode, Mode::Live(_, Via::Events)) {
            e.sse.clone()
        } else if self.text {
            e.text.clone()
        } else {
            e.binary.clone()
        }
    }

    pub(crate) fn consume<P: WorthProgram>(
        &mut self,
        server: &WorthHttpServer<P>,
        input: &mut &[u8],
        now: Timestamp,
        shared: &mut Shared,
        verified_chunk: &mut bool,
    ) {
        while (!input.is_empty() || self.verifying()) && !self.abort {
            match &self.mode {
                Mode::Pending(_) | Mode::Closing(_) => break,
                Mode::Live(_, Via::Events) => {
                    self.abort = true;
                    break;
                }
                Mode::Http => {
                    if !self.out.empty() {
                        break;
                    }
                    if let Err(e) = self.dispatch(server, input, shared, verified_chunk) {
                        self.out
                            .control(framing::problem(&e, Some(crate::error::declared::<P>)));
                        self.mode = Mode::Closing(None);
                        self.request = None;
                        break;
                    }
                    if self.verifying() {
                        break;
                    }
                    if matches!(self.mode, Mode::Live(..)) {
                        self.deadlines
                            .restart_keepalive(now, server.limits.keepalive_timeout);
                        self.deadlines.end_read();
                        self.deliver(now, None, server.limits);
                    } else if self.out.transferring() || self.pending() {
                        self.deadlines.end_read();
                    } else if self.request.as_ref().is_some_and(|req| req.uploading())
                        || self.request.is_none() && self.header.is_empty()
                    {
                        self.deadlines.restart_read(now, server.limits.read_timeout);
                    }
                }
                Mode::Live(_, Via::Socket) => match self.decoder.read(input) {
                    Err(Error::TooLarge) => self.finish(1009, server.limits),
                    Err(_) => self.finish(1002, server.limits),
                    Ok(None) => break,
                    Ok(Some((op, bytes))) => self.message(server, op, bytes, now, &shared.live),
                },
            }
        }
        if matches!(self.mode, Mode::Live(_, Via::Socket)) {
            if self.decoder.partial() || self.tls.as_ref().is_some_and(|t| t.partial()) {
                self.deadlines.begin_read(now, server.limits.read_timeout);
            } else {
                self.deadlines.end_read();
            }
        }
    }

    fn message<P: WorthProgram>(
        &mut self,
        server: &WorthHttpServer<P>,
        op: u8,
        data: Vec<u8>,
        now: Timestamp,
        reactor: &Arc<Alarm>,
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
            crate::wire::json(&data)
        } else {
            WorthBin::decode(&data)
        };
        let Ok(frame) = incoming else {
            self.finish(1007, server.limits);
            return;
        };
        let result = self.command(server, frame, op == 1, now, reactor);
        let response = match result {
            Ok(Some(frame)) => frame,
            Ok(None) => return,
            Err(e) => WorthFrame::Answer(
                crate::error::collapse_for_wire(&e, Some(crate::error::declared::<P>)).1,
            ),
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
        now: Timestamp,
        reactor: &Arc<Alarm>,
    ) -> Result<Option<WorthFrame>, Error> {
        let Mode::Live(caller, Via::Socket) = &self.mode else {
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
                    credential: None,
                    key: Some(key),
                    expected: expected.map(crate::ExpectedHead::into_cursor),
                };
                let value = server
                    .router
                    .write(&server.open_session(&server.standing(caller)?)?, action)?;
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
            server.open_session(&server.standing(caller)?)?,
            &path,
            params,
            reactor,
        )?);
        self.text = text;
        self.deliver(now, cursor.as_deref(), server.limits);
        Ok(None)
    }
}
