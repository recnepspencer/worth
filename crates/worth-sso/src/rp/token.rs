//! The checks an external ID token passes before it names anyone: its
//! algorithm is one the provider was registered with, its signature
//! verifies under the provider's key, and its issuer, audience, nonce,
//! time window and `at_hash` are this sign-in's.
use super::keys::Jwk;
use crate::{
    policy::{InteropAlg, TokenAlg},
    wire::json::Json,
    Error,
};
use aws_lc_rs::{
    digest::{digest, SHA256, SHA512},
    signature::{UnparsedPublicKey, ECDSA_P256_SHA256_FIXED, ED25519},
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use worth_query_host::Timestamp;

/// What this sign-in expects of the ID token that ends it.
pub(crate) struct Expected<'a> {
    pub issuer: &'a str,
    pub client_id: &'a str,
    pub nonce: &'a str,
    pub now: Timestamp,
    /// The access token issued with it, which `at_hash` must name.
    pub access_token: Option<&'a str>,
}

fn segment(text: &str) -> Result<Vec<u8>, Error> {
    URL_SAFE_NO_PAD
        .decode(text)
        .map_err(|_| Error::FederationRefused)
}

/// The three segments of a compact JWS.
fn split(token: &str) -> Result<[&str; 3], Error> {
    let mut parts = token.split('.');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(h), Some(p), Some(s), None) => Ok([h, p, s]),
        _ => Err(Error::FederationRefused),
    }
}

/// The algorithm and key id `token`'s header names. `none`, any HMAC and
/// every algorithm outside `allowed` are refused before a key is sought.
pub(crate) fn header(token: &str, allowed: &[InteropAlg]) -> Result<(InteropAlg, String), Error> {
    let [head, _, _] = split(token)?;
    let head = Json::parse(&segment(head)?).ok_or(Error::FederationRefused)?;
    let name = head.get("alg").and_then(Json::as_str);
    let alg = match name.and_then(TokenAlg::from_wire_name) {
        Some(TokenAlg::Interop(alg)) if allowed.contains(&alg) => alg,
        Some(TokenAlg::Interop(_) | TokenAlg::Hybrid) | None => {
            return Err(Error::FederationRefused)
        }
    };
    let kid = head.get("kid").and_then(Json::as_str);
    if head.get("crit").is_some() {
        return Err(Error::FederationRefused);
    }
    Ok((alg, kid.ok_or(Error::FederationRefused)?.to_owned()))
}

/// The claims of `token`, signed with `alg` under `key`, once every check
/// of `expected` holds.
pub(crate) fn verify_id_token(
    token: &str,
    alg: InteropAlg,
    key: &Jwk,
    expected: &Expected<'_>,
) -> Result<Json, Error> {
    let [head, payload, signature] = split(token)?;
    let signed = token.as_bytes().get(..head.len() + 1 + payload.len());
    let signed = signed.ok_or(Error::FederationRefused)?;
    let signature = segment(signature)?;
    let verified = match (alg, key) {
        (InteropAlg::Es256, Jwk::Es256(point)) => {
            UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, point).verify(signed, &signature)
        }
        (InteropAlg::EdDsa, Jwk::Ed25519(point)) => {
            UnparsedPublicKey::new(&ED25519, point).verify(signed, &signature)
        }
        (InteropAlg::Es256 | InteropAlg::EdDsa, Jwk::Es256(_) | Jwk::Ed25519(_)) => {
            return Err(Error::FederationRefused)
        }
    };
    verified.map_err(|_| Error::FederationRefused)?;
    let claims = Json::parse(&segment(payload)?).ok_or(Error::FederationRefused)?;
    check(&claims, alg, expected)?;
    Ok(claims)
}

fn check(claims: &Json, alg: InteropAlg, expected: &Expected<'_>) -> Result<(), Error> {
    let text = |name: &str| claims.get(name).and_then(Json::as_str);
    let audience = match claims.get("aud") {
        Some(Json::String(aud)) => *aud == *expected.client_id,
        // A token for several audiences must say which party asked for it.
        Some(Json::Array(auds)) => {
            auds.iter().any(|a| a.as_str() == Some(expected.client_id))
                && (auds.len() == 1 || claims.get("azp").is_some())
        }
        _ => false,
    };
    // A token naming the party it was issued to must name this client.
    let party = (claims.get("azp")).is_none_or(|azp| azp.as_str() == Some(expected.client_id));
    let now = expected.now.unix_micros();
    let expires = seconds(claims.get("exp")).ok_or(Error::FederationRefused)?;
    let not_before = match claims.get("nbf") {
        Some(nbf) => seconds(Some(nbf)).ok_or(Error::FederationRefused)?,
        None => i64::MIN,
    };
    let at_hash = match (expected.access_token, claims.get("at_hash")) {
        (Some(access), Some(claimed)) => claimed.as_str() == Some(&at_hash(alg, access)),
        (_, None) => true,
        (None, Some(_)) => false,
    };
    let holds = text("iss") == Some(expected.issuer)
        && audience
        && party
        && text("nonce") == Some(expected.nonce)
        && now < expires
        && now >= not_before
        && at_hash;
    holds.then_some(()).ok_or(Error::FederationRefused)
}

/// A NumericDate, in microseconds: whole seconds only.
fn seconds(value: Option<&Json>) -> Option<i64> {
    let Some(Json::Number(text)) = value else {
        return None;
    };
    text.parse::<i64>().ok()?.checked_mul(1_000_000)
}

/// The left half of the access token's digest under `alg`'s hash.
fn at_hash(alg: InteropAlg, access_token: &str) -> String {
    let hash = match alg {
        InteropAlg::Es256 => digest(&SHA256, access_token.as_bytes()),
        InteropAlg::EdDsa => digest(&SHA512, access_token.as_bytes()),
    };
    let bytes = hash.as_ref();
    URL_SAFE_NO_PAD.encode(bytes.get(..bytes.len() / 2).unwrap_or_default())
}
