use crate::{
    claims::TokenClaims,
    framing::{seal_hybrid, UnverifiedToken},
    policy::TokenPolicy,
    ring::HybridKeyRing,
    Error,
};
use worth_query_host::Timestamp;

/// Writes hybrid access tokens, and reads tokens under one policy.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WorthTokenCodec {
    policy: TokenPolicy,
}

impl WorthTokenCodec {
    pub const fn new(policy: TokenPolicy) -> Self {
        Self { policy }
    }

    /// Signs `claims` with both halves of the ring's active key. The policy
    /// widens only what is read, so every token written is hybrid.
    pub fn encode(&self, ring: &HybridKeyRing, claims: &TokenClaims) -> Result<String, Error> {
        let key = ring.signer();
        seal_hybrid(key.key_id(), &claims.to_payload()?, |signed| {
            key.sign(signed)
        })
    }

    /// Verifies `token` at `now` against the ring key its header names.
    pub fn decode(
        &self,
        ring: &HybridKeyRing,
        token: &str,
        now: Timestamp,
    ) -> Result<TokenClaims, Error> {
        let token = UnverifiedToken::parse(token)?;
        ring.verifying(token.key_id())?
            .verify(&token, self.policy, now)
    }
}

/// Verifies tokens against a ring it can neither sign with nor change.
/// Rotation and retirement on the ring take effect here at once.
#[derive(Clone, Debug)]
pub struct TokenVerifier {
    ring: HybridKeyRing,
    codec: WorthTokenCodec,
}

impl TokenVerifier {
    pub fn verify(&self, token: &str, now: Timestamp) -> Result<TokenClaims, Error> {
        self.codec.decode(&self.ring, token, now)
    }
}

impl HybridKeyRing {
    /// A verification-only view of this ring under `policy`.
    pub fn verifier(&self, policy: TokenPolicy) -> TokenVerifier {
        TokenVerifier {
            ring: self.clone(),
            codec: WorthTokenCodec::new(policy),
        }
    }
}
