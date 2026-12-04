//! Authenticate bounded local messages and compare their MACs.

use sha2::{Digest, Sha256};

/// Pure RFC 2104 HMAC-SHA256 using workspace `sha2`.
pub(crate) fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut block = [0_u8; 64];
    if key.len() > 64 {
        let hashed = Sha256::digest(key);
        block[..32].copy_from_slice(&hashed);
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36_u8; 64];
    let mut opad = [0x5c_u8; 64];
    for idx in 0..64 {
        ipad[idx] ^= block[idx];
        opad[idx] ^= block[idx];
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(message);
    let inner_digest = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_digest);
    outer.finalize().into()
}

/// Constant-time 32-byte equality check (no early exit).
pub(crate) fn constant_time_eq_32(left: &[u8; 32], right: &[u8; 32]) -> bool {
    let mut diff = 0_u8;
    for idx in 0..32 {
        diff |= left[idx] ^ right[idx];
    }
    std::hint::black_box(diff) == 0
}
