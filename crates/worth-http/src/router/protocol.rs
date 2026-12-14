//! Endpoints whose callers authenticate by message, not by session:
//! identity protocol exchanges and signed webhooks.
use super::{
    table::{Methods, RouteEntry},
    WorthHttpRouter,
};
use crate::Error;
use bytes::Bytes;
use http::{request::Parts, Method, Response};
use std::sync::Arc;
use worth_query_decl::WorthProgram;
use worth_query_host::Timestamp;

type Handler = dyn Fn(&Parts, Bytes, Timestamp) -> Result<Response<Bytes>, Error> + Send + Sync;

#[derive(Clone)]
pub(crate) struct Protocol {
    pub max_body_bytes: usize,
    pub handle: Arc<Handler>,
}

impl<P: WorthProgram> WorthHttpRouter<P> {
    /// Mount a GET or POST handler that receives the request head, the
    /// exact body bytes and the home's time. No credential is checked and
    /// no session opens: the handler must verify the message itself.
    ///
    /// A body may reach the smaller of the route's limit and
    /// `HttpLimits::max_body_bytes`. The response keeps the handler's
    /// status and headers. Framing headers are refused, and a response
    /// without `Cache-Control` is sent as private.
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
        let route = Protocol {
            max_body_bytes,
            handle: Arc::new(handler),
        };
        let methods = if method == Method::GET {
            Methods::get(route)
        } else if method == Method::POST {
            Methods::post(route)
        } else {
            return Err(Error::Configuration);
        };
        self.insert(path, RouteEntry::Protocol(methods))
    }
}
