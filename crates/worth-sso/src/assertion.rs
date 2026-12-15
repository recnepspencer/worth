//! RFC 7523 client authentication by `private_key_jwt`, in this crate's
//! hybrid compact framing: a workload signs `iss`, `sub`, `aud`, `jti` and
//! `exp` with ML-DSA-65 and Ed25519 under its own domain tag, so an
//! assertion never verifies as an access token, nor one as it.
use crate::{
    claims::MAX_WORKLOAD_NAME,
    framing::{seal_in, UnverifiedToken, CLIENT_ASSERTION_DOMAIN},
    policy::TokenAlg,
    Error, HybridSigningKey, HybridVerifyingKey,
};
use std::time::Duration;
use worth_query_decl::{BoundedString, WorthBinaryValue};
use worth_value::{decode_admitted, encode_column, DecodeBudget, Timestamp};

/// The longest an assertion may live from when it is presented, so its
/// spent `jti` need never be compared against one older.
pub const MAX_ASSERTION_LIFETIME: Duration = Duration::from_secs(300);
const MAX_AUDIENCE: usize = 2048;

#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.client_assertion")]
struct Payload {
    iss: BoundedString<MAX_WORKLOAD_NAME>,
    sub: BoundedString<MAX_WORKLOAD_NAME>,
    aud: BoundedString<MAX_AUDIENCE>,
    jti: [u8; 16],
    exp: Timestamp,
}

impl HybridSigningKey {
    /// An RFC 7523 client assertion for workload `client_id`: `iss` and
    /// `sub` are both `client_id`, `aud` the token endpoint it is sent to,
    /// and `jti` unique to this assertion, which the identity home accepts
    /// once. It must expire within [`MAX_ASSERTION_LIFETIME`] of use.
    pub fn client_assertion(
        &self,
        client_id: &str,
        audience: &str,
        jti: [u8; 16],
        expires_at: Timestamp,
    ) -> Result<String, Error> {
        let name = || BoundedString::new(client_id).map_err(|_| Error::ClaimsRefused);
        let payload = encode_column(&Payload {
            iss: name()?,
            sub: name()?,
            aud: BoundedString::new(audience).map_err(|_| Error::ClaimsRefused)?,
            jti,
            exp: expires_at,
        })?;
        seal_in(
            CLIENT_ASSERTION_DOMAIN,
            self.key_id(),
            &payload.into_vec(),
            |signed| self.sign(signed),
        )
    }
}

/// A well-formed assertion whose signature nobody has checked yet.
pub(crate) struct UnverifiedAssertion {
    token: UnverifiedToken,
    payload: Payload,
}

/// An assertion both signatures of the workload's key verified.
pub(crate) struct Assertion {
    pub jti: [u8; 16],
}

impl UnverifiedAssertion {
    pub(crate) fn parse(text: &str) -> Result<Self, Error> {
        let token = UnverifiedToken::parse_in(CLIENT_ASSERTION_DOMAIN, text)?;
        let payload = decode_admitted::<Payload>(token.payload(), DecodeBudget::STORED)
            .map_err(|_| Error::MalformedToken)?;
        Ok(Self { token, payload })
    }

    /// The workload it says it is, to find the key that must verify it.
    pub(crate) fn issuer(&self) -> &str {
        self.payload.iss.as_str()
    }

    /// Checks both signatures under `key`, that `iss` and `sub` are both
    /// `client_id`, that `aud` is exactly `audience`, and that it is
    /// unexpired at `now` and expires within the lifetime allowed.
    pub(crate) fn verify(
        self,
        key: &HybridVerifyingKey,
        client_id: &str,
        audience: &str,
        now: Timestamp,
    ) -> Result<Assertion, Error> {
        let token = &self.token;
        if token.alg() != TokenAlg::Hybrid || token.key_id() != key.key_id() {
            return Err(Error::AlgorithmRefused);
        }
        if !key.verifies_hybrid(token.signed(), token.signature()) {
            return Err(Error::SignatureInvalid);
        }
        let p = &self.payload;
        if p.iss.as_str() != client_id || p.sub.as_str() != client_id {
            return Err(Error::ClaimsRefused);
        }
        if p.aud.as_str() != audience {
            return Err(Error::AudienceRefused);
        }
        let lifetime = i64::try_from(MAX_ASSERTION_LIFETIME.as_micros()).unwrap_or(i64::MAX);
        let latest = now.unix_micros().saturating_add(lifetime);
        if now >= p.exp || p.exp.unix_micros() > latest {
            return Err(Error::Expired);
        }
        Ok(Assertion { jti: p.jti })
    }
}
