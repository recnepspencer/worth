use bytes::Bytes;
use http::{header, Request};
use http_body::Body;
use http_body_util::{BodyExt, LengthLimitError, Limited};
use hyper::body::Incoming;

use crate::protocol::ProblemDetails;

use super::HttpLimits;

pub(super) fn check_limits(
    request: &Request<Incoming>,
    limits: HttpLimits,
    bounded: bool,
) -> Result<(), ProblemDetails> {
    let head_start = request.method().as_str().len().saturating_add(
        request
            .uri()
            .path_and_query()
            .map_or(0, |value| value.as_str().len()),
    );
    let head_len = request
        .headers()
        .iter()
        .fold(head_start, |total, (name, value)| {
            total
                .saturating_add(name.as_str().len())
                .saturating_add(value.len())
                .saturating_add(4)
        });
    if head_len > limits.max_header_bytes {
        return Err(ProblemDetails::headers_too_large());
    }
    let headers = request.headers().get_all(header::CONTENT_LENGTH);
    let mut lengths = headers.iter();
    let declared = lengths
        .next()
        .map(|value| {
            value
                .to_str()
                .ok()
                .and_then(|value| value.parse::<u64>().ok())
                .ok_or_else(ProblemDetails::bad_request)
        })
        .transpose()?;
    if lengths.next().is_some() {
        return Err(ProblemDetails::bad_request());
    }
    let maximum = limits.max_json_body_bytes as u64;
    if bounded
        && (declared.is_some_and(|length| length > maximum)
            || request.body().size_hint().lower() > maximum)
    {
        return Err(ProblemDetails::too_large());
    }
    Ok(())
}

pub(super) async fn bounded_body(body: Incoming, maximum: usize) -> Result<Bytes, ProblemDetails> {
    Limited::new(body, maximum)
        .collect()
        .await
        .map(|body| body.to_bytes())
        .map_err(|error| {
            if error.is::<LengthLimitError>() {
                ProblemDetails::too_large()
            } else {
                ProblemDetails::bad_request()
            }
        })
}
