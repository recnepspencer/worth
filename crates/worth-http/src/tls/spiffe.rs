//! The SPIFFE id of a verified X.509-SVID: its one `spiffe://` URI SAN.
//! A minimal DER walk over the certificate rustls already verified:
//! `Certificate -> TBSCertificate -> [3] extensions -> subjectAltName ->
//! uniformResourceIdentifier`. Anything it cannot walk names no peer.

/// `id-ce-subjectAltName` (2.5.29.17), its OID contents.
const SUBJECT_ALT_NAME: &[u8] = &[0x55, 0x1d, 0x11];
const SEQUENCE: u8 = 0x30;
const OID: u8 = 0x06;
const BOOLEAN: u8 = 0x01;
const OCTET_STRING: u8 = 0x04;
const EXTENSIONS: u8 = 0xa3;
const URI_NAME: u8 = 0x86;

/// The DER element at the front of `der`: its tag, contents and what
/// follows it. Only definite lengths of at most four bytes.
fn element(der: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = der.split_first()?;
    let (&first, rest) = rest.split_first()?;
    let (length, rest) = match first < 0x80 {
        true => (usize::from(first), rest),
        false => {
            let (bytes, rest) = rest.split_at_checked(usize::from(first & 0x7f))?;
            if bytes.is_empty() || bytes.len() > 4 {
                return None;
            }
            let length = bytes.iter().try_fold(0usize, |length, byte| {
                length.checked_mul(256)?.checked_add(usize::from(*byte))
            })?;
            (length, rest)
        }
    };
    let (contents, rest) = rest.split_at_checked(length)?;
    Some((tag, contents, rest))
}

/// The contents of the element at the front of `der` when it is `tag`.
fn expect(der: &[u8], tag: u8) -> Option<&[u8]> {
    match element(der)? {
        (found, contents, _) if found == tag => Some(contents),
        _ => None,
    }
}

/// Every element of `der`, in order; `None` if one does not parse.
fn elements(mut der: &[u8]) -> Option<Vec<(u8, &[u8])>> {
    let mut out = Vec::new();
    while !der.is_empty() {
        let (tag, contents, rest) = element(der)?;
        out.push((tag, contents));
        der = rest;
    }
    Some(out)
}

/// The URI SANs of DER certificate `cert`.
fn uri_names(cert: &[u8]) -> Option<Vec<&str>> {
    let tbs = expect(expect(cert, SEQUENCE)?, SEQUENCE)?;
    let mut uris = Vec::new();
    for (tag, contents) in elements(tbs)? {
        if tag != EXTENSIONS {
            continue;
        }
        for (_, extension) in elements(expect(contents, SEQUENCE)?)? {
            let (OID, oid, fields) = element(extension)? else {
                return None;
            };
            if oid != SUBJECT_ALT_NAME {
                continue;
            }
            let value = match element(fields)? {
                (BOOLEAN, _, rest) => expect(rest, OCTET_STRING)?,
                (OCTET_STRING, value, _) => value,
                _ => return None,
            };
            for (tag, name) in elements(expect(value, SEQUENCE)?)? {
                if tag == URI_NAME {
                    uris.push(std::str::from_utf8(name).ok()?);
                }
            }
        }
    }
    Some(uris)
}

/// The SPIFFE id DER certificate `cert` carries: exactly one `spiffe://`
/// URI SAN, or none at all.
pub(crate) fn spiffe_id(cert: &[u8]) -> Option<String> {
    let names = uri_names(cert)?;
    let mut spiffe = names.into_iter().filter(|uri| uri.starts_with("spiffe://"));
    let id = spiffe.next()?;
    match spiffe.next() {
        Some(_) => None,
        None => Some(id.to_owned()),
    }
}
