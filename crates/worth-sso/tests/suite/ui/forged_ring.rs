use worth_sso::{HybridKeyRing, HybridSigningKey, HybridVerifyingKey, KeyId, TokenClaims, TokenVerifier};

fn sign_with_a_verifier(tokens: &TokenVerifier, claims: &TokenClaims) {
    let _ = tokens.encode(claims);
    let _ = worth_sso::codec::encode(&tokens.ring, claims);
}

fn sign_with_a_public_key(key: HybridVerifyingKey) -> HybridKeyRing {
    HybridKeyRing::new(key)
}

fn sign_outside_an_identity_home(key: HybridSigningKey) -> HybridKeyRing {
    HybridKeyRing::new(key)
}

fn main() {
    let _ = (sign_with_a_verifier, sign_with_a_public_key, sign_outside_an_identity_home);
    let _ = KeyId([0; 32]);
}
