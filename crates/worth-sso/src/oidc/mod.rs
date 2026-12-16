//! The OpenID Connect provider's external documents: discovery, the JWKS
//! and the JWS-signed ID and logout tokens. Every one is signed by both
//! halves of the ring's active key; no classical-only signature is made.
mod client;

pub use client::OidcClient;

use crate::{
    identity::{hex, random},
    policy::TokenAlg,
    ring::HybridKeyRing,
    wire::json::{self, Json},
    Error,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use worth_query_host::Timestamp;

/// Compact JWS (RFC 7515) of `claims`, an object already written as JSON,
/// signed over its first two segments by the ring's active key.
fn jws(ring: &HybridKeyRing, typ: &str, claims: &str) -> Result<String, Error> {
    let key = ring.signer()?;
    let header = json::object([
        ("alg", json::quote(TokenAlg::Hybrid.wire_name())),
        ("kid", json::quote(&hex(&key.key_id().to_bytes()))),
        ("typ", json::quote(typ)),
    ]);
    let input = [header.as_bytes(), claims.as_bytes()]
        .map(|part| URL_SAFE_NO_PAD.encode(part))
        .join(".");
    let signature = URL_SAFE_NO_PAD.encode(key.sign(input.as_bytes())?);
    Ok(format!("{input}.{signature}"))
}

/// What an ID or logout token says of one session.
pub(crate) struct TokenSubject<'a> {
    pub issuer: &'a str,
    pub client_id: &'a str,
    /// The subject's directory key, its `sub`.
    pub subject: &'a str,
    /// The session family, its `sid`.
    pub family_id: [u8; 16],
    pub issued_at: Timestamp,
}

impl TokenSubject<'_> {
    fn claims(&self) -> [(&'static str, String); 5] {
        [
            ("iss", json::quote(self.issuer)),
            ("sub", json::quote(self.subject)),
            ("aud", json::quote(self.client_id)),
            ("iat", seconds(self.issued_at)),
            ("sid", json::quote(&hex(&self.family_id))),
        ]
    }
}

fn seconds(at: Timestamp) -> String {
    (at.unix_micros() / 1_000_000).to_string()
}

/// An OpenID Connect ID token, valid until `expires_at`.
pub(crate) fn id_token(
    ring: &HybridKeyRing,
    about: &TokenSubject<'_>,
    nonce: &str,
    expires_at: Timestamp,
) -> Result<String, Error> {
    let extra = [("exp", seconds(expires_at)), ("nonce", json::quote(nonce))];
    jws(
        ring,
        "JWT",
        &json::object(about.claims().into_iter().chain(extra)),
    )
}

/// A back-channel logout token (OpenID Connect Back-Channel Logout 1.0).
pub(crate) fn logout_token(
    ring: &HybridKeyRing,
    about: &TokenSubject<'_>,
) -> Result<String, Error> {
    let event = "{\"http://schemas.openid.net/event/backchannel-logout\":{}}";
    let extra = [
        ("jti", json::quote(&hex(&random::<16>()?))),
        ("events", event.into()),
    ];
    let claims = json::object(about.claims().into_iter().chain(extra));
    jws(ring, "logout+jwt", &claims)
}

/// The claims of an ID token this ring's active or retiring key signed,
/// expired or not.
pub(crate) fn signed_claims(ring: &HybridKeyRing, token: &str) -> Option<Json> {
    let segments: Vec<&str> = token.split('.').collect();
    let [header, claims, signature] = segments.as_slice() else {
        return None;
    };
    let decode = |segment: &str| URL_SAFE_NO_PAD.decode(segment).ok();
    let head = Json::parse(&decode(header)?)?;
    let kid = head.get("kid")?.as_str()?;
    let typ = head.get("typ")?.as_str()?;
    if head.get("alg")?.as_str()? != TokenAlg::Hybrid.wire_name() || typ != "JWT" {
        return None;
    }
    let key = (ring.keys().ok()?.verifying.into_values())
        .find(|key| hex(&key.key_id().to_bytes()) == kid)?;
    let signed = token.get(..header.len() + 1 + claims.len())?;
    key.verifies_hybrid(signed.as_bytes(), &decode(signature)?)
        .then(|| Json::parse(&decode(claims)?))?
}

/// `/.well-known/openid-configuration` for `issuer`.
pub(crate) fn discovery(issuer: &str, scopes: &[&str]) -> String {
    let endpoint = |path: &str| json::quote(&format!("{issuer}{path}"));
    let list = |items: &[&str]| {
        let items: Vec<String> = items.iter().map(|item| json::quote(item)).collect();
        format!("[{}]", items.join(","))
    };
    json::object([
        ("issuer", json::quote(issuer)),
        ("authorization_endpoint", endpoint("/oauth/authorize")),
        ("token_endpoint", endpoint("/oauth/token")),
        ("jwks_uri", endpoint("/.well-known/jwks.json")),
        ("revocation_endpoint", endpoint("/oauth/revoke")),
        ("end_session_endpoint", endpoint("/oauth/logout")),
        ("scopes_supported", list(scopes)),
        ("response_types_supported", list(&["code"])),
        (
            "grant_types_supported",
            list(&["authorization_code", "refresh_token"]),
        ),
        ("subject_types_supported", list(&["public"])),
        (
            "id_token_signing_alg_values_supported",
            list(&[TokenAlg::Hybrid.wire_name()]),
        ),
        ("code_challenge_methods_supported", list(&["S256"])),
        ("token_endpoint_auth_methods_supported", list(&["none"])),
        ("backchannel_logout_supported", "true".into()),
        ("backchannel_logout_session_supported", "true".into()),
    ])
}

/// `/.well-known/jwks.json`: every key the ring trusts, active and
/// retiring, as the ML-DSA-65 key followed by the Ed25519 key.
pub(crate) fn jwks(ring: &HybridKeyRing) -> Result<String, Error> {
    let keys: Vec<String> = (ring.keys()?.verifying.values())
        .map(|key| {
            let public = [key.ml_dsa_65(), key.ed25519()].concat();
            json::object([
                ("kty", json::quote("AKP")),
                ("alg", json::quote(TokenAlg::Hybrid.wire_name())),
                ("use", json::quote("sig")),
                ("kid", json::quote(&hex(&key.key_id().to_bytes()))),
                ("pub", json::quote(&URL_SAFE_NO_PAD.encode(public))),
            ])
        })
        .collect();
    Ok(format!("{{\"keys\":[{}]}}", keys.join(",")))
}
