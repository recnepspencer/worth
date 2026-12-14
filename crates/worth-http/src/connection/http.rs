use super::{Mode, ParkedConn};
use crate::{
    framing::{self, get, token, Head},
    live::Alarm,
    router::media::{Payload, Route},
    router::Action,
    server::{Caller, Permit},
    socket, wire, Error, WorthHttpServer,
};
use bytes::Bytes;
use http::StatusCode;
use serde_json::Value;
use std::{borrow::Cow, sync::Arc};
use worth_query_decl::WorthProgram;
use worth_query_host::Session;

enum Input {
    Json(Vec<u8>),
    Field(Payload),
}

pub(super) struct Request {
    head: Head,
    caller: Caller,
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
        if head.headers.contains_key("upgrade")
            || token(&head.headers, "connection", "upgrade")
            || head.headers.contains_key("idempotency-key")
        {
            return Err(Error::Invalid);
        }
        let (_, params) = params(&head.path)?;
        let (Self::Blob(_, begin) | Self::Secret(begin)) = self;
        begin(session, head, &params, limits)
    }
}

impl Request {
    pub(super) fn uploading(&self) -> bool {
        matches!(self.body, Input::Field(Payload::Upload(_)))
    }

    fn consume(&mut self, input: &mut &[u8]) -> Result<bool, Error> {
        let limit = match &self.body {
            Input::Field(Payload::Upload(upload)) => upload.remaining,
            Input::Field(Payload::Ready(_) | Payload::Secret(..)) | Input::Json(_) => self.limit,
        };
        self.head
            .body
            .consume(input, limit, |bytes| match &mut self.body {
                Input::Field(payload) => payload.push(bytes),
                Input::Json(json) => {
                    json.extend_from_slice(bytes);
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
        reactor: &Arc<Alarm>,
        verified_chunk: &mut bool,
    ) -> Result<(), Error> {
        if let Some(req) = &self.request {
            server.check_standing(&req.caller)?;
        } else {
            let Some(head) = framing::head(&mut self.header, input, server.limits)? else {
                return Ok(());
            };
            let path = head
                .path
                .split_once('?')
                .map_or(head.path.as_str(), |(p, _)| p);
            let route = server.router.fields.get(path);
            let limit = if matches!(route, Some(Route::Blob(..))) {
                server.limits.max_upload_bytes
            } else {
                server.limits.max_body_bytes
            };
            head.body.check_limit(limit)?;
            let permit = server.admit(false)?;
            let caller = server.authorize(&head.headers)?;
            let body = match route {
                Some(route) => Input::Field(route.begin(
                    server.open_session(&caller)?,
                    &head,
                    server.limits,
                )?),
                None => Input::Json(Vec::new()),
            };
            self.request = Some(Box::new(Request {
                head,
                caller,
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
        if let Input::Field(Payload::Upload(upload)) = &mut request.body
            && !upload.ready(verified_chunk)?
        {
            request.verifying = true;
            self.read_deadline = None;
            return Ok(());
        }
        let Request {
            head,
            caller,
            _permit,
            body,
            ..
        } = *self.request.take().ok_or(Error::Invalid)?;
        let close = head.close || server.draining();
        match body {
            Input::Field(payload) => {
                server.check_standing(&caller)?;
                self.out.transfer(payload.finish()?, close, caller, _permit);
            }
            Input::Json(bytes) => {
                if head.headers.contains_key("upgrade")
                    || token(&head.headers, "connection", "upgrade")
                {
                    if head.post || head.close || head.path != "/ws" {
                        return Err(Error::Invalid);
                    }
                    self.out.preamble(socket::upgrade(&head.headers)?);
                    self.mode = Mode::Socket(caller);
                    return Ok(());
                }
                let session = server.open_session(&caller)?;
                return self.json(server, session, head, bytes, reactor);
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
        head: Head,
        body: Vec<u8>,
        reactor: &Arc<Alarm>,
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
        } else if let Some((media, content)) = server.router.dev_resource(&head.path)? {
            if expected.is_some() {
                return Err(Error::Precondition);
            }
            (media, Cow::Borrowed(content), None)
        } else {
            let (path, params) = params(&head.path)?;
            if token(headers, "accept", "text/event-stream") {
                if expected.is_some() {
                    return Err(Error::Precondition);
                }
                let peer = server.router.subscribe(session, path, &params, reactor)?;
                self.mode = Mode::Events;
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
fn params(target: &str) -> Result<(&str, Value), Error> {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
    let Some((path, query)) = target.split_once('?') else {
        return Ok((target, Value::Null));
    };
    let bytes = URL_SAFE_NO_PAD
        .decode(query.strip_prefix("params=").ok_or(Error::Invalid)?)
        .map_err(|_| Error::Invalid)?;
    Ok((
        path,
        serde_json::from_slice(&bytes).map_err(|_| Error::Invalid)?,
    ))
}
