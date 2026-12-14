use worth_sso::{
    HybridKeyRing, HybridVerifyingKey, KeyId, TokenClaims, TokenVerifier,
    WorthTokenCodec,
};

fn sign_with_a_verifier(tokens: &TokenVerifier, claims: &TokenClaims) {
    let _ = tokens.encode(claims);
    let _ = WorthTokenCodec::default().encode(&tokens.ring, claims);
}

fn sign_with_a_public_key(key: HybridVerifyingKey) -> HybridKeyRing {
    HybridKeyRing::new(key)
}

fn main() {
    let _ = (sign_with_a_verifier, sign_with_a_public_key);
    let _ = KeyId([0; 32]);
}
