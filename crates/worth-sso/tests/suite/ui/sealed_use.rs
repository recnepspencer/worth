use worth_query_host::{KeyProvider, Timestamp};
use worth_sso::*;
use worth_value::{SecretBinding, SecretEnvelope};

fn open(
    provider: &dyn KeyProvider,
    binding: SecretBinding<'_>,
    sealed: &SecretEnvelope,
) -> Result<HybridKeyRing, Error> {
    Ok(HybridKeyRing::new(HybridSigningKey::open(
        provider, binding, sealed,
    )?))
}

fn read(key: &HybridVerifyingKey, token: &str, now: Timestamp) -> Result<TokenClaims, Error> {
    key.verify(&UnverifiedToken::parse(token)?, TokenPolicy::HybridPqOnly, now)
}

fn main() {
    let _ = (open, read);
    let _ = TokenPolicy::InteropAllowed(&[InteropAlg::EdDsa]);
}
