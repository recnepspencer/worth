//! How a proposal merges, and the key a caller retries it under.

use super::super::BranchDenial;

/// How a merge is made.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MergeOptions {
    reapply: Option<u64>,
}

impl MergeOptions {
    /// Apply again the merge `undo_commit` undid, under new identities. Without
    /// it, merging a source whose merge stands undone refuses: its changes are
    /// already in the target's history, and a merge would silently keep them out.
    pub const fn reapply_undone_merge(self, undo_commit: u64) -> Self {
        Self {
            reapply: Some(undo_commit),
        }
    }

    pub(in crate::application_home::branch_catalog) const fn reapplied(self) -> Option<u64> {
        self.reapply
    }
}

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
