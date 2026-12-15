use worth_query_host::Timestamp;
use worth_sso::{HybridKeyRing, HybridVerifyingKey, TokenVerifier, UnverifiedToken};

fn verify(key: &HybridVerifyingKey, token: &UnverifiedToken, now: Timestamp) {
    let _ = key.verify(token, now);
}

fn verifier(ring: &HybridKeyRing) -> TokenVerifier {
    ring.verifier()
}

fn main() {
    let _ = (verify, verifier);
}
