//! Endpoints whose callers authenticate by message, not by session:
//! identity protocol exchanges and signed webhooks.
use super::{table::RouteEntry, WorthHttpRouter};
use crate::{framing, Error};
use bytes::Bytes;
use http::{request::Parts, Method, Response};
use std::{collections::BTreeMap, sync::Arc};
use worth_query_decl::{Timestamp, WorthProgram};
use worth_query_host::CancellationToken;

type InlineHandler =
    dyn Fn(&Parts, Bytes, Timestamp) -> Result<Response<Bytes>, Error> + Send + Sync;
pub(crate) type WorkerHandler = dyn Fn(&Parts, Bytes, Timestamp, &CancellationToken) -> Result<Response<Bytes>, Error>
    + Send
    + Sync;

/// Where a handler runs.
#[derive(Clone)]
pub(crate) enum Handler {
    Inline(Arc<InlineHandler>),
    Worker(Arc<WorkerHandler>),
}

#[derive(Clone)]
pub(crate) struct Protocol {
    pub max_body_bytes: usize,
    pub handler: Handler,
}

impl<P: WorthProgram> WorthHttpRouter<P> {
    /// Mount a GET, POST, PUT, PATCH or DELETE handler that receives the
    /// request head, the exact body bytes and the home's time. No
    /// credential is checked and no session opens: the handler must verify
    /// the message itself. GET and DELETE requests carry no body.
    ///
    /// A path may end in one `/*` segment, such as `/scim/v2/Users/*`,
    /// which matches exactly one non-empty segment there. A route mounted
    /// at the exact path wins. Any other `*` is a configuration error.
    ///
    /// Startup refuses a route limit above `HttpLimits::max_body_bytes`.
    /// The response keeps the handler's status and headers. Framing headers are refused, and a response
    /// without `Cache-Control` is sent as private.
    ///
    /// The handler runs on the reactor and delays every other connection.
    /// Mount one that may block with [`Self::async_protocol_route`].
    pub fn protocol_route(
        &mut self,
        method: Method,
        path: &'static str,
        max_body_bytes: usize,
        handler: impl Fn(&Parts, Bytes, Timestamp) -> Result<Response<Bytes>, Error>
            + Send
            + Sync
            + 'static,
    ) -> Result<(), Error> {
        self.protocol(
            method,
            path,
            max_body_bytes,
            Handler::Inline(Arc::new(handler)),
        )
    }

    /// Mount a protocol handler that may block, such as one that calls
    /// another service. It runs on a small pool of threads while the
    /// reactor serves other connections, and otherwise reads and answers
    /// exactly as under [`Self::protocol_route`].
    ///
    /// An answer is due within `HttpLimits::read_timeout` of the whole
    /// request, queueing included. At that instant, or when the peer
    /// leaves, the connection closes without a reply and the token reads
    /// as stopped. A handler must check the token between blocking calls:
    /// until it returns it occupies its thread and counts against
    /// `HttpLimits::max_concurrent_requests`.
    pub fn async_protocol_route(
        &mut self,
        method: Method,
        path: &'static str,
        max_body_bytes: usize,
        handler: impl Fn(&Parts, Bytes, Timestamp, &CancellationToken) -> Result<Response<Bytes>, Error>
            + Send
            + Sync
            + 'static,
    ) -> Result<(), Error> {
        self.protocol(
            method,
            path,
            max_body_bytes,
            Handler::Worker(Arc::new(handler)),
        )
    }

    fn protocol(
        &mut self,
        method: Method,
        path: &'static str,
        max_body_bytes: usize,
        handler: Handler,
    ) -> Result<(), Error> {
        let method = framing::Method::of(method.as_str()).ok_or(Error::Configuration)?;
        let route = Protocol {
            max_body_bytes: if method.carries_body() {
                max_body_bytes
            } else {
                0
            },
            handler,
        };
        self.insert(
            path,
            RouteEntry::Protocol(BTreeMap::from([(method, route)])),
        )
    }
}
