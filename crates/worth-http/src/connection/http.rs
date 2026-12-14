use super::{Mode, ParkedConn, Shared, Via};
use crate::{
    framing::{self, get, token, Head},
    pending::Call,
    router::{
        media::{Payload, Route},
        protocol::{Handler, Protocol},
        table::AuthGate,
        Action,
    },
    server::{Caller, Permit},
    socket, wire, Error, WorthHttpServer,
};
use bytes::Bytes;
use http::StatusCode;
use serde_json::Value;
use std::borrow::Cow;
use worth_query_decl::WorthProgram;
use worth_query_host::Session;

/// Only a session route's input carries a caller.
enum Input {
    Json(Caller, Vec<u8>),
    Field(Caller, Payload),
    Protocol(Protocol, Vec<u8>),
}

pub(super) struct Request {
    head: Head,
    _permit: Permit,
    body: Input,
    limit: usize,
    verifying: bool,
}

impl<P> Route<P> {
    fn begin(
        &self,
        session: Session<P>,
        head: &Head,
        limits: crate::HttpLimits,
    ) -> Result<Payload, Error> {
        if head.upgrades() || head.headers.contains_key("idempotency-key") {
            return Err(Error::Invalid);
        }
        let params = params(head.query())?;
        let (Self::Blob(_, begin) | Self::Secret(begin)) = self;
        begin(session, head, &params, limits)
    }
}

impl Request {
    pub(super) fn uploading(&self) -> bool {
        matches!(self.body, Input::Field(_, Payload::Upload(_)))
    }

    fn caller(&self) -> Option<&Caller> {
        match &self.body {
            Input::Json(caller, _) | Input::Field(caller, _) => Some(caller),
            Input::Protocol(..) => None,
        }
    }

    fn consume(&mut self, input: &mut &[u8]) -> Result<bool, Error> {
        let limit = match &self.body {
            Input::Field(_, Payload::Upload(upload)) => upload.remaining,
            Input::Field(_, Payload::Ready(_) | Payload::Secret(..))
            | Input::Json(..)
            | Input::Protocol(..) => self.limit,
        };
        self.head
            .body
            .consume(input, limit, |bytes| match &mut self.body {
                Input::Field(_, payload) => payload.push(bytes),
                Input::Json(_, body) | Input::Protocol(_, body) => {
                    body.extend_from_slice(bytes);
                    Ok(())
                }
            })
    }
}

impl ParkedConn {
    pub(crate) fn verifying(&self) -> bool {
        self.request.as_ref().is_some_and(|r| r.verifying)
    }

    /// Streaming mounts need their authenticated session at the head.
    /// JSON requests can wait until the whole bounded body has arrived.
    pub(super) fn dispatch<P: WorthProgram>(
        &mut self,
        server: &WorthHttpServer<P>,
        input: &mut &[u8],
        shared: &mut Shared,
        verified_chunk: &mut bool,
    ) -> Result<(), Error> {
        if let Some(req) = &self.request {
            if let Some(caller) = req.caller() {
                server.check_standing(caller)?;
            }
        } else {
            let Some(head) = framing::head(&mut self.header, input, server.limits)? else {
                return Ok(());
            };
            let gate = server.router.gate(&head)?;
            let limit = match gate {
                AuthGate::Session(Some(Route::Blob(..))) => server.limits.max_upload_bytes,
                AuthGate::Session(Some(Route::Secret(_)) | None) => server.limits.max_body_bytes,
                AuthGate::Protocol(route) => route.max_body_bytes.min(server.limits.max_body_bytes),
            };
            head.body.check_limit(limit)?;
            let permit = server.admit(false)?;
            let body = match gate {
                AuthGate::Session(route) => {
                    let caller = server.authorize(&head.headers)?;
                    match route {
                        Some(route) => {
                            let session = server.open_session(&caller)?;
                            Input::Field(caller, route.begin(session, &head, server.limits)?)
                        }
                        None => Input::Json(caller, Vec::new()),
                    }
                }
                AuthGate::Protocol(_) if head.upgrades() => return Err(Error::Invalid),
                AuthGate::Protocol(route) => Input::Protocol(route.clone(), Vec::new()),
            };
            self.request = Some(Box::new(Request {
                head,
                _permit: permit,
                body,
                limit,
                verifying: false,
            }));
        }
        let request = self.request.as_mut().ok_or(Error::Invalid)?;
        if !request.verifying && !request.consume(input)? {
            return Ok(());
        }
        if let Input::Field(_, Payload::Upload(upload)) = &mut request.body
            && !upload.ready(verified_chunk)?
        {
            request.verifying = true;
            self.deadlines.end_read();
            return Ok(());
        }
        let Request {
            head,
            _permit,
            body,
            ..
        } = *self.request.take().ok_or(Error::Invalid)?;
        let close = head.close || server.draining();
        match body {
            Input::Protocol(route, body) => {
                let (head, now) = (head.into_parts()?, server.home.clock()?);
                match route.handler {
                    Handler::Inline(handle) => {
                        let reply = handle(&head, body.into(), now)?;
                        self.out.control(framing::respond(reply, close)?);
                    }
                    Handler::Worker(handle) => {
                        let call = Call {
                            handle,
                            head,
                            body: body.into(),
                            now,
                            close,
                        };
                        self.mode = Mode::Pending(shared.waiting.ask(call, _permit)?);
                        return Ok(());
                    }
                }
            }
            Input::Field(caller, payload) => {
                server.check_standing(&caller)?;
                self.out.transfer(payload.finish()?, close, caller, _permit);
            }
            Input::Json(caller, bytes) => {
                if head.upgrades() {
                    if head.post || head.close || head.path != "/ws" {
                        return Err(Error::Invalid);
                    }
                    self.out.preamble(socket::upgrade(&head.headers)?);
                    self.mode = Mode::Live(caller, Via::Socket);
                    return Ok(());
                }
                let session = server.open_session(&caller)?;
                return self.json(server, session, caller, head, bytes, shared);
            }
        }
        if close {
            self.mode = Mode::Closing(None);
        }
        Ok(())
    }

    fn json<P: WorthProgram>(
        &mut self,
        server: &WorthHttpServer<P>,
        session: Session<P>,
        caller: Caller,
        head: Head,
        body: Vec<u8>,
        shared: &Shared,
    ) -> Result<(), Error> {
        let headers = &head.headers;
        let expected = get(headers, "if-match")?;
        let key = get(headers, "idempotency-key")?;
        let (media, content, tag) = if head.post {
            let expected = expected.map(strong_tag).transpose()?;
            let input = serde_json::from_slice(&body).map_err(|_| Error::Invalid)?;
            let action = Action {
                path: head.path,
                input,
                key: key.map(str::to_owned),
                expected,
            };
            let result = server.router.write(&session, action)?;
            ("application/json", Cow::Owned(result.to_string()), None)
        } else if key.is_some() {
            return Err(Error::Invalid);
        } else if let Some(feed) = server.router.feed_at(head.route())? {
            let (media, content) = feed.resource(head.query())?;
            if expected.is_some() {
                return Err(Error::Precondition);
            }
            (media, Cow::Borrowed(content), None)
        } else {
            let (path, params) = (head.route(), params(head.query())?);
            if token(headers, "accept", "text/event-stream") {
                if expected.is_some() {
                    return Err(Error::Precondition);
                }
                let peer = server
                    .router
                    .subscribe(session, path, &params, &shared.live)?;
                self.mode = Mode::Live(caller, Via::Events);
                self.peer = Some(peer);
                self.out.preamble(Bytes::from_static(framing::SSE));
                return Ok(());
            }
            let page = server.router.read(&session, path, &params)?;
            let cursor = wire::cursor(&page)?;
            if let Some(tag) = expected
                && strong_tag(tag)? != cursor
            {
                return Err(Error::Precondition);
            }
            (
                "application/json",
                Cow::Owned(page.to_string()),
                Some(cursor),
            )
        };
        let close = head.close || server.draining();
        self.out.control(framing::reply(
            StatusCode::OK,
            media,
            &content,
            tag.as_deref(),
            close,
        ));
        if close {
            self.mode = Mode::Closing(None);
        }
        Ok(())
    }
}

fn strong_tag(tag: &str) -> Result<String, Error> {
    tag.strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .filter(|s| !s.contains('"'))
        .map(str::to_owned)
        .ok_or(Error::Precondition)
}

/// Query parameters use one base64url JSON value, also accepted as the
/// Subscribe params value. Empty requests have a null parameter.
fn params(query: Option<&str>) -> Result<Value, Error> {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
    let Some(query) = query else {
        return Ok(Value::Null);
    };
    let bytes = URL_SAFE_NO_PAD
        .decode(query.strip_prefix("params=").ok_or(Error::Invalid)?)
        .map_err(|_| Error::Invalid)?;
    serde_json::from_slice(&bytes).map_err(|_| Error::Invalid)
}
