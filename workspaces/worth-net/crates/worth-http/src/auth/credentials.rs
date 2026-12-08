use http::header;
use x509_parser::{extensions::GeneralName, parse_x509_certificate};

use super::{HttpAuthParts, HttpAuthRefusal};

pub struct Bearer;

impl Bearer {
    /// Extract a single RFC 6750 bearer value for the caller's verifier.
    pub fn extract<'a>(parts: &HttpAuthParts<'a>) -> Result<Option<&'a str>, HttpAuthRefusal> {
        let values = parts.headers.get_all(header::AUTHORIZATION);
        let mut values = values.iter();
        let Some(value) = values.next() else {
            return Ok(None);
        };
        let invalid = HttpAuthRefusal::InvalidCredential;
        if values.next().is_some() {
            return Err(invalid);
        }
        let value = value.to_str().map_err(|_| invalid)?;
        let (scheme, token) = value.split_once(' ').ok_or(invalid)?;
        if !scheme.eq_ignore_ascii_case("Bearer") {
            return Err(invalid);
        }
        let token = token.trim_start_matches(' ');
        let data = token.trim_end_matches('=');
        if data.is_empty()
            || !data.bytes().all(|byte| {
                byte.is_ascii_alphanumeric()
                    || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'+' | b'/')
            })
        {
            return Err(invalid);
        }
        Ok(Some(token))
    }
}

pub struct MtlsSpiffe;

impl MtlsSpiffe {
    /// Extract a SPIFFE URI from the authenticated peer's leaf. The verifier
    /// selects accepted trust domains and application principal identities.
    pub fn extract<'a>(parts: &HttpAuthParts<'a>) -> Result<Option<&'a str>, HttpAuthRefusal> {
        let Some(leaf) = parts.peer_tls_cert_chain.and_then(|chain| chain.first()) else {
            return Ok(None);
        };
        let invalid = HttpAuthRefusal::InvalidCredential;
        let (remaining, certificate) =
            parse_x509_certificate(leaf.as_ref()).map_err(|_| invalid)?;
        if !remaining.is_empty() {
            return Err(invalid);
        }
        let san = certificate
            .subject_alternative_name()
            .map_err(|_| invalid)?
            .ok_or(invalid)?;
        let mut uris = san
            .value
            .general_names
            .iter()
            .filter_map(|name| match name {
                GeneralName::URI(uri) => Some(*uri),
                _ => None,
            });
        let uri = uris.next().ok_or(invalid)?;
        if uris.next().is_some() || !is_spiffe(uri) {
            return Err(invalid);
        }
        Ok(Some(uri))
    }
}

fn is_spiffe(uri: &str) -> bool {
    let Some((domain, path)) = uri
        .strip_prefix("spiffe://")
        .and_then(|uri| uri.split_once('/'))
    else {
        return false;
    };
    !domain.is_empty()
        && domain.len() <= 255
        && domain.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'-' | b'_')
        })
        && path.split('/').all(|segment| {
            !segment.is_empty()
                && !matches!(segment, "." | "..")
                && segment
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
        })
}
