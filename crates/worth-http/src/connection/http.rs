use super::{Mode, ParkedConn};
use crate::{
    framing::{self, get, token, Head},
    router::Action,
    server::{Caller, Permit},
    socket, wire, Error, WorthHttpServer,
};
use bytes::Bytes;
use http::StatusCode;
use mio::Waker;
use serde_json::Value;
use std::sync::Arc;
use worth_query_decl::WorthProgram;

pub(super) struct Request {
    head: Head,
    caller: Caller,
    _permit: Permit,
    body: Vec<u8>,
}

impl ParkedConn {
    pub(super) fn http<P: WorthProgram>(
        &mut self,
        server: &WorthHttpServer<P>,
        input: &mut &[u8],
        waker: &Arc<Waker>,
    ) -> Result<(), Error> {
        if let Some(req) = &self.request {
            server.check_standing(&req.caller)?;
        } else {
            let Some(head) = framing::head(&mut self.header, input, server.limits)? else {
                return Ok(());
            };
            let permit = server.admit(false)?;
            let caller = server.authorize(&head.headers)?;
            self.request = Some(Box::new(Request {
                head,
                caller,
                _permit: permit,
                body: Vec::new(),
            }));
        }
        let req = self.request.as_mut().ok_or(Error::Invalid)?;
        if !req
            .head
            .body
            .consume(input, &mut req.body, server.limits.max_body_bytes)?
        {
            return Ok(());
        }
        let req = *self.request.take().ok_or(Error::Invalid)?;
        self.dispatch(server, req, waker)
    }

    fn dispatch<P: WorthProgram>(
        &mut self,
        server: &WorthHttpServer<P>,
        req: Request,
        waker: &Arc<Waker>,
    ) -> Result<(), Error> {
        let Request {
            head,
            caller,
            _permit,
            body,
        } = req;
        let headers = &head.headers;
        if headers.contains_key("upgrade") || token(headers, "connection", "upgrade") {
            if head.post || head.close || head.path != "/ws" {
                return Err(Error::Invalid);
            }
            self.out.preamble(socket::upgrade(headers)?);
            self.mode = Mode::Socket(caller);
            return Ok(());
        }
        let session = server.open_session(&caller)?;
        let expected = get(headers, "if-match")?;
        let key = get(headers, "idempotency-key")?;
        let (answer, tag) = if head.post {
            let expected = expected.map(strong_tag).transpose()?;
            let input = serde_json::from_slice(&body).map_err(|_| Error::Invalid)?;
            let action = Action {
                path: head.path,
                input,
                key: key.map(str::to_owned),
                expected,
            };
            (server.router.write(&session, action)?, None)
        } else {
            if key.is_some() {
                return Err(Error::Invalid);
            }
            let (path, params) = params(&head.path)?;
            if token(headers, "accept", "text/event-stream") {
                if expected.is_some() {
                    return Err(Error::Precondition);
                }
                let peer = server.router.subscribe(session, path, &params, waker)?;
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
            (page, Some(cursor))
        };
        let close = head.close || server.draining();
        self.out.control(framing::reply(
            StatusCode::OK,
            &answer,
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
