//! The key a caller sends a branch request under, and retries it with.

use super::super::BranchDenial;

/// The key a caller sends a branch request under, and sends again to learn what
/// the first one did. It is the caller's: two principals' equal keys are apart.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BranchRequestKey(String);

/// No key holds more than this many bytes.
pub const BRANCH_REQUEST_KEY_MAXIMUM_BYTES: usize = 128;

impl BranchRequestKey {
    pub fn new(key: &str) -> Result<Self, BranchDenial> {
        match key.is_empty() || key.len() > BRANCH_REQUEST_KEY_MAXIMUM_BYTES {
            true => Err(BranchDenial::InvalidRequestKey),
            false => Ok(Self(key.to_owned())),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}
