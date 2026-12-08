mod context;
mod controller;
mod cursor;
mod policy;
mod source;
mod sse;
mod websocket;
mod worker;

pub(crate) use context::{StreamContext, StreamLease};
pub use policy::{BackpressurePolicy, LiveStreamPolicy, WebSocketSubprotocol};
pub(crate) use source::{Binding, LiveQuery, Marker, ObservedChannel, Row, SourceFactory};
pub(crate) use sse::{SseEndpoint, SseRoute};
pub(crate) use websocket::{SocketRoute, SocketSources};
pub(crate) use worker::LiveWorker;

use std::convert::Infallible;

use bytes::Bytes;
use http::Response;
use http_body_util::{combinators::UnsyncBoxBody, BodyExt};

use crate::protocol::HttpResponse;

pub(crate) type WireResponse = Response<UnsyncBoxBody<Bytes, Infallible>>;

pub(crate) fn fixed(response: HttpResponse) -> WireResponse {
    response.map(BodyExt::boxed_unsync)
}
