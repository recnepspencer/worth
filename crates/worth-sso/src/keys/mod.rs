mod seeds;
mod signing;
mod verifying;

pub use signing::HybridSigningKey;
pub use verifying::HybridVerifyingKey;

use crate::Error;

/// The bytes an application domain signs: `domain || message`. Every
/// domain of this crate begins `worth.sso.`, and no JWS signing input holds
/// a NUL, so one label ending in its only NUL keeps these signatures from
/// ever verifying as a token, assertion, delta or ID token.
fn in_domain(domain: &[u8], message: &[u8]) -> Result<Vec<u8>, Error> {
    match domain.split_last() {
        Some((0, label))
            if !label.is_empty() && !label.contains(&0) && !label.starts_with(b"worth.sso.") =>
        {
            Ok([domain, message].concat())
        }
        _ => Err(Error::DomainRefused),
    }
}
