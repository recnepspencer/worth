use crate::{
    claims::TokenClaims,
    framing::{seal_hybrid, UnverifiedToken},
    policy::TokenPolicy,
    ring::HybridKeyRing,
    Error,
};
use worth_query_host::Timestamp;

/// Signs `claims` with both halves of the ring's active key. Every token
/// written is hybrid; a policy widens only what is read.
pub(crate) fn encode(ring: &HybridKeyRing, claims: &TokenClaims) -> Result<String, Error> {
    let key = ring.signer()?;
    seal_hybrid(key.key_id(), &claims.to_payload()?, |signed| {
        key.sign(signed)
    })
}

/// Verifies tokens for one audience against a ring it can neither sign
/// with nor change. The ring reads its identity home on every call, so a
/// rotation or retirement through any handle takes effect here at once,
/// and the verifier keeps that home open while it lives.
#[derive(Clone, Debug)]
pub struct TokenVerifier {
    ring: HybridKeyRing,
    policy: TokenPolicy,
    audience: Box<str>,
}

impl TokenVerifier {
    /// Checks `token` at `now` against the ring key its header names.
    pub fn verify(&self, token: &str, now: Timestamp) -> Result<TokenClaims, Error> {
        let token = UnverifiedToken::parse(token)?;
        (self.ring.verifying(token.key_id())?).verify(&token, self.policy, &self.audience, now)
    }
}

impl HybridKeyRing {
    /// A verification-only view of this ring under `policy`, admitting
    /// tokens issued for `audience` alone.
    pub fn verifier(&self, policy: TokenPolicy, audience: &str) -> TokenVerifier {
        TokenVerifier {
            ring: self.clone(),
            policy,
            audience: audience.into(),
        }
    }
}
