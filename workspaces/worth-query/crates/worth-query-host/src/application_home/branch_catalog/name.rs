//! The names and revisions callers author.

use super::BranchDenial;

const MAXIMUM_BYTES: usize = 128;
/// Names the Home gives its own references.
const RESERVED: [&str; 5] = [
    "refs/",
    "environment-",
    "query-product-",
    "workspace-",
    "gesture-",
];

/// A named branch: ASCII letters, digits, `.`, `_`, `-` and `/`.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct BranchName(String);

impl BranchName {
    pub fn new(name: &str) -> Result<Self, BranchDenial> {
        let spelled = |byte: u8| byte.is_ascii_alphanumeric() || b"._-/".contains(&byte);
        let segments = name.split('/').all(|segment| !segment.is_empty());
        if name.len() > MAXIMUM_BYTES || !segments || !name.bytes().all(spelled) {
            return Err(BranchDenial::InvalidName);
        }
        if RESERVED.iter().any(|reserved| name.starts_with(reserved))
            || worth_query_execution::facade::product::WorthQueryWorkspaceBranchName::is_reserved(
                name,
            )
        {
            return Err(BranchDenial::ReservedName);
        }
        Ok(Self(name.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A branch head's movement count, used as an expected-head check.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, serde::Serialize)]
pub struct ProductRevision(pub(super) u64);

impl ProductRevision {
    pub const fn get(self) -> u64 {
        self.0
    }
}
