//! The compact token layout and the exact bytes a signature covers:
//! `domain tag || header || 0x00 || payload`. The header's fields are fixed
//! width or length-prefixed, so no two tokens share signed bytes.
use crate::{key_id::KeyId, policy::TokenAlg, Error};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use std::fmt;
use worth_query_decl::{BoundedString, WorthBinaryValue};
use worth_value::{decode_admitted, encode_column, DecodeBudget};

const ACCESS_TOKEN_DOMAIN: &[u8] = b"worth.sso.access-token.v1\0";
/// What a workload's private key JWT signs, so it never verifies as an
/// access token, nor an access token as it.
pub(crate) const CLIENT_ASSERTION_DOMAIN: &[u8] = b"worth.sso.client-assertion.v1\0";
/// A hybrid token with the longest admitted principal key is under 6 KiB.
const MAX_TOKEN_BYTES: usize = 8 * 1024;

#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.token_header")]
struct Header {
    alg: BoundedString<32>,
    kid: [u8; 32],
}

/// A well-formed token whose signature nobody has checked. It names the key
/// that should verify it and discloses nothing it claims.
pub struct UnverifiedToken {
    alg: TokenAlg,
    key_id: KeyId,
    signed: Vec<u8>,
    payload_at: usize,
    signature: Vec<u8>,
}

impl UnverifiedToken {
    pub fn parse(token: &str) -> Result<Self, Error> {
        Self::parse_in(ACCESS_TOKEN_DOMAIN, token)
    }

    /// Reads a token framed under `domain`.
    pub(crate) fn parse_in(domain: &[u8], token: &str) -> Result<Self, Error> {
        if token.len() > MAX_TOKEN_BYTES {
            return Err(Error::MalformedToken);
        }
        let mut segments = token.split('.');
        let (Some(header), Some(payload), Some(signature), None) = (
            segments.next(),
            segments.next(),
            segments.next(),
            segments.next(),
        ) else {
            return Err(Error::MalformedToken);
        };
        let header_bytes = segment(header)?;
        let header = decode_admitted::<Header>(&header_bytes, DecodeBudget::STORED)
            .map_err(|_| Error::MalformedToken)?;
        let (signed, payload_at) = signing_input(domain, &header_bytes, &segment(payload)?);
        Ok(Self {
            alg: TokenAlg::from_wire_name(header.alg.as_str()).ok_or(Error::AlgorithmRefused)?,
            key_id: KeyId::new(header.kid),
            signed,
            payload_at,
            signature: segment(signature)?,
        })
    }

    /// The key this token says signed it.
    pub fn key_id(&self) -> KeyId {
        self.key_id
    }

    pub(crate) fn alg(&self) -> TokenAlg {
        self.alg
    }

    pub(crate) fn signed(&self) -> &[u8] {
        &self.signed
    }

    pub(crate) fn signature(&self) -> &[u8] {
        &self.signature
    }

    pub(crate) fn payload(&self) -> &[u8] {
        self.signed.get(self.payload_at..).unwrap_or_default()
    }
}

impl fmt::Debug for UnverifiedToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UnverifiedToken")
            .field("key_id", &self.key_id)
            .finish_non_exhaustive()
    }
}

/// Frames `payload` under a hybrid header, signs it, and joins the segments.
pub(crate) fn seal_hybrid(
    key_id: KeyId,
    payload: &[u8],
    sign: impl FnOnce(&[u8]) -> Result<Vec<u8>, Error>,
) -> Result<String, Error> {
    seal_in(ACCESS_TOKEN_DOMAIN, key_id, payload, sign)
}

/// Frames `payload` under a hybrid header in `domain` and signs it.
pub(crate) fn seal_in(
    domain: &[u8],
    key_id: KeyId,
    payload: &[u8],
    sign: impl FnOnce(&[u8]) -> Result<Vec<u8>, Error>,
) -> Result<String, Error> {
    let header = encode_column(&Header {
        alg: BoundedString::new(TokenAlg::Hybrid.wire_name()).map_err(|_| Error::MalformedToken)?,
        kid: key_id.to_bytes(),
    })?
    .into_vec();
    let signature = sign(&signing_input(domain, &header, payload).0)?;
    Ok([header.as_slice(), payload, &signature]
        .map(|bytes| URL_SAFE_NO_PAD.encode(bytes))
        .join("."))
}

fn segment(text: &str) -> Result<Vec<u8>, Error> {
    URL_SAFE_NO_PAD
        .decode(text)
        .map_err(|_| Error::MalformedToken)
}

/// The signed bytes, and where the payload starts in them.
fn signing_input(domain: &[u8], header: &[u8], payload: &[u8]) -> (Vec<u8>, usize) {
    let mut signed = [domain, header, &[0]].concat();
    let payload_at = signed.len();
    signed.extend_from_slice(payload);
    (signed, payload_at)
}
