//! Responses and request parts shared by the routes. Every refusal of a
//! route is one fixed response, so a caller cannot tell an unknown subject
//! from a suspended one, a wrong credential, an expired challenge or an
//! unregistered client.
use crate::{grant::CookieSecret, Error};
use bytes::Bytes;
use http::{header, request::Parts, HeaderValue, Response, StatusCode};
use std::time::Duration;
use worth_http::matches_media_type;
use worth_query_decl::WorthBinaryValue;
use worth_value::{decode_admitted, encode_column, DecodeBudget};

/// The media type of every `/auth` body.
pub(super) const BINARY: &str = "application/octet-stream";
const FORM: &str = "application/x-www-form-urlencoded";
const COOKIE: &str = "worth_sso";

pub(super) type Reply = Result<Response<Bytes>, Error>;

pub(super) fn respond(
    status: StatusCode,
    media: Option<&'static str>,
    body: Vec<u8>,
) -> Response<Bytes> {
    let mut response = Response::new(Bytes::from(body));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    if let Some(media) = media {
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(media));
    }
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

pub(super) fn binary<T: WorthBinaryValue>(value: &T) -> Reply {
    Ok(respond(
        StatusCode::OK,
        Some(BINARY),
        encode_column(value)?.into_vec(),
    ))
}

pub(super) fn json(body: String) -> Reply {
    Ok(respond(
        StatusCode::OK,
        Some("application/json"),
        body.into_bytes(),
    ))
}

pub(super) fn done() -> Reply {
    Ok(respond(StatusCode::NO_CONTENT, None, Vec::new()))
}

pub(super) fn redirect(location: &str) -> Reply {
    let mut response = respond(StatusCode::FOUND, None, Vec::new());
    let location = HeaderValue::from_str(location).map_err(|_| Error::ClientRefused)?;
    response.headers_mut().insert(header::LOCATION, location);
    Ok(response)
}

/// The one refusal of every `/auth` route.
pub(super) fn auth_refused() -> Response<Bytes> {
    respond(StatusCode::UNAUTHORIZED, None, Vec::new())
}

/// The one refusal of an OAuth route, as RFC 6749 section 5.2 names it.
pub(super) fn oauth_refused(error: &'static str) -> Response<Bytes> {
    let body = format!("{{\"error\":\"{error}\"}}");
    respond(
        StatusCode::BAD_REQUEST,
        Some("application/json"),
        body.into_bytes(),
    )
}

pub(super) fn decode<T: WorthBinaryValue>(body: &[u8]) -> Result<T, Error> {
    decode_admitted(body, DecodeBudget::STORED).map_err(|_| Error::CredentialRefused)
}

/// The request's one `Content-Type`.
fn content_type(parts: &Parts) -> Option<&str> {
    let mut values = parts.headers.get_all(header::CONTENT_TYPE).iter();
    let value = values.next()?.to_str().ok();
    values.next().is_none().then_some(value?)
}

/// A body of the route's media type. A browser sends an `/auth` body of
/// the binary type cross-site only after a CORS preflight, which these
/// routes never pass, so that type is matched exactly. An OAuth form may
/// name its type in any case and add `charset=utf-8`, as `fetch` does.
pub(super) fn require_media(parts: &Parts, binary: bool) -> Result<(), Error> {
    let given = content_type(parts).ok_or(Error::MissingCredential)?;
    let admitted = if binary {
        given == BINARY
    } else {
        let charset = given.split_once(';').is_none_or(|(_, param)| {
            let (name, value) = param.split_once('=').unwrap_or_default();
            name.trim().eq_ignore_ascii_case("charset")
                && value.trim().eq_ignore_ascii_case("utf-8")
        });
        matches_media_type(given, FORM) && charset
    };
    admitted.then_some(()).ok_or(Error::MissingCredential)
}

/// The one session cookie the request carries.
pub(super) fn cookie(parts: &Parts) -> Result<CookieSecret, Error> {
    CookieSecret::from_wire(cookie_named(parts, COOKIE)?)
}

/// The value of the one cookie `name` the request carries.
pub(super) fn cookie_named<'a>(parts: &'a Parts, name: &str) -> Result<&'a str, Error> {
    let mut found = parts
        .headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|line| line.split(';'))
        .filter_map(|pair| pair.trim().strip_prefix(name)?.strip_prefix('='));
    match (found.next(), found.next()) {
        (Some(value), None) => Ok(value),
        (Some(_), Some(_)) | (None, Some(_) | None) => Err(Error::MissingCredential),
    }
}

/// Sets the session cookie for `lifetime`, or clears it.
pub(super) fn with_cookie(reply: Reply, value: &str, lifetime: Duration) -> Reply {
    let mut response = reply?;
    let line = format!(
        "{COOKIE}={value}; Path=/auth; HttpOnly; Secure; SameSite=Strict; Max-Age={}",
        lifetime.as_secs()
    );
    let line = HeaderValue::from_str(&line).map_err(|_| Error::MalformedGrant)?;
    response.headers_mut().insert(header::SET_COOKIE, line);
    Ok(response)
}
