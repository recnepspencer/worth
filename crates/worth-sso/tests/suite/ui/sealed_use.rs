use worth_query_host::{KeyProvider, Timestamp};
use worth_sso::*;
use worth_value::{SecretBinding, SecretEnvelope};

fn open(
    provider: &dyn KeyProvider,
    binding: SecretBinding<'_>,
    sealed: &SecretEnvelope,
) -> Result<KeyId, Error> {
    Ok(HybridSigningKey::open(provider, binding, sealed)?.key_id())
}

fn read(key: &HybridVerifyingKey, token: &str, now: Timestamp) -> Result<TokenClaims, Error> {
    let policy = TokenPolicy::HybridPqOnly;
    key.verify(&UnverifiedToken::parse(token)?, policy, "home-a", now)
}

fn rotate(idp: &IdentityHome, wire: &str) -> Result<IssuedSession, Error> {
    let presented = RefreshTokenSecret::from_wire(wire)?;
    let _: RefreshTokenDigest = presented.digest();
    idp.rotate_refresh(&presented, "home-a")
}

fn main() {
    let _ = (open, read, rotate);
    let _ = TokenPolicy::InteropAllowed(&[InteropAlg::EdDsa]);
}
