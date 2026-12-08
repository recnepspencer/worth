use data_encoding::BASE64;
use http::{header, request::Parts, HeaderMap, Version};
use ring::digest::{Context, SHA1_FOR_LEGACY_USE_ONLY};

pub(super) enum Refusal {
    InvalidRequest,
    UnsupportedVersion,
}

pub(super) fn accept(parts: &Parts, protocol: &str) -> Result<String, Refusal> {
    let headers = &parts.headers;
    if parts.version != Version::HTTP_11
        || !token(headers, header::CONNECTION, "upgrade", false)
        || !token(headers, header::UPGRADE, "websocket", false)
        || !token(headers, header::SEC_WEBSOCKET_PROTOCOL, protocol, true)
        || single(headers, header::HOST)?.is_empty()
        || headers.contains_key(header::TRANSFER_ENCODING)
        || (headers.contains_key(header::CONTENT_LENGTH)
            && single(headers, header::CONTENT_LENGTH)? != "0")
    {
        return Err(Refusal::InvalidRequest);
    }
    if single(headers, header::SEC_WEBSOCKET_VERSION)? != "13" {
        return Err(Refusal::UnsupportedVersion);
    }
    let key = single(headers, header::SEC_WEBSOCKET_KEY)?;
    let mut nonce = [0; 18];
    if key.len() != BASE64.encode_len(16) || BASE64.decode_mut(key.as_bytes(), &mut nonce) != Ok(16)
    {
        return Err(Refusal::InvalidRequest);
    }
    let mut digest = Context::new(&SHA1_FOR_LEGACY_USE_ONLY);
    digest.update(key.as_bytes());
    digest.update(b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
    Ok(BASE64.encode(digest.finish().as_ref()))
}

fn single(headers: &HeaderMap, name: header::HeaderName) -> Result<&str, Refusal> {
    let mut all = headers.get_all(name).iter();
    let value = all
        .next()
        .and_then(|value| value.to_str().ok())
        .ok_or(Refusal::InvalidRequest)?;
    if all.next().is_some() {
        return Err(Refusal::InvalidRequest);
    }
    Ok(value)
}

fn token(
    headers: &HeaderMap,
    name: header::HeaderName,
    expected: &str,
    case_sensitive: bool,
) -> bool {
    headers
        .get_all(name)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(',').map(str::trim))
        .any(|token| {
            if case_sensitive {
                token == expected
            } else {
                token.eq_ignore_ascii_case(expected)
            }
        })
}
