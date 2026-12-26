//! The parts of a message that name things: a request target's single
//! query parameter and a header's media type.
use super::Head;
use crate::Error;

/// Whether a `Content-Type` value, or one `Accept` item, names `expected`.
/// The type and subtype compare case-insensitively and `;` parameters are
/// ignored (RFC 9110, section 8.3.1).
pub fn matches_media_type(header_value: &str, expected: &str) -> bool {
    header_value
        .split_once(';')
        .map_or(header_value, |(kind, _)| kind)
        .trim()
        .eq_ignore_ascii_case(expected)
}

/// `url` with `key=value` added to its query, both percent-encoded: `?`
/// starts a query and `&` extends one. A fragment stays last.
pub fn append_query_param(url: &str, key: &str, value: &str) -> String {
    let (base, fragment) = url
        .split_once('#')
        .map_or((url, None), |(base, fragment)| (base, Some(fragment)));
    let separator = match base.split_once('?') {
        None => "?",
        Some((_, query)) if query.is_empty() || query.ends_with('&') => "",
        Some(_) => "&",
    };
    let mut out = format!("{base}{separator}");
    encode(&mut out, key);
    out.push('=');
    encode(&mut out, value);
    if let Some(fragment) = fragment {
        out.push('#');
        out.push_str(fragment);
    }
    out
}

impl Head {
    /// The value of a query that is exactly one `key=value` pair, decoded.
    /// A target without a query has none; any other query is refused.
    pub fn query_param(&self, key: &str) -> Result<Option<String>, Error> {
        let Some(query) = self.query() else {
            return Ok(None);
        };
        let value = query
            .strip_prefix(key)
            .and_then(|rest| rest.strip_prefix('='))
            .filter(|value| !value.contains('&'))
            .ok_or(Error::Invalid)?;
        decode(value).map(Some)
    }
}

fn encode(out: &mut String, text: &str) {
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
}

pub(crate) fn decode(text: &str) -> Result<String, Error> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        if byte != b'%' {
            out.push(byte);
            continue;
        }
        let pair = [bytes.next(), bytes.next()];
        let [Some(high), Some(low)] = pair else {
            return Err(Error::Invalid);
        };
        let digit = |b: u8| char::from(b).to_digit(16).ok_or(Error::Invalid);
        out.push(u8::try_from(digit(high)? * 16 + digit(low)?).map_err(|_| Error::Invalid)?);
    }
    String::from_utf8(out).map_err(|_| Error::Invalid)
}
