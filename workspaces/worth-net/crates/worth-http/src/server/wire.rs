use std::io;

use bytes::Bytes;
use http::Response;
use http_body_util::{combinators::UnsyncBoxBody, BodyExt};

use crate::{protocol::HttpResponse, realtime};

pub(crate) type WireResponse = Response<UnsyncBoxBody<Bytes, io::Error>>;

pub(crate) fn fixed(response: HttpResponse) -> WireResponse {
    response.map(|body| body.map_err(|never| match never {}).boxed_unsync())
}

pub(super) fn infallible(response: realtime::WireResponse) -> WireResponse {
    response.map(|body| body.map_err(|never| match never {}).boxed_unsync())
}
