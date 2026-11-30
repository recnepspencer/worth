//! The durable name of a modal gesture's World branch. The ordinal lets a
//! reopened Home identify gesture forks without a second catalog.

/// A request to allocate the reserved World name for a gesture fork.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorthQueryWorkspaceBranchName;

impl WorthQueryWorkspaceBranchName {
    const PREFIX: &str = "query-gesture-.";
    const MAXIMUM_LABEL: usize = 64;

    pub const fn gesture() -> Self {
        Self
    }

    /// A nonblank label of at most 64 ASCII letters, digits, spaces, `_` or `-`.
    pub fn valid_label(label: &str) -> bool {
        label.len() <= Self::MAXIMUM_LABEL
            && !label.trim().is_empty()
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b' ' | b'_' | b'-'))
    }

    pub(super) fn with_ordinal(&self, ordinal: u64) -> String {
        format!("{}{ordinal}", Self::PREFIX)
    }

    /// The ordinal of a gesture fork's World name.
    pub fn parse(name: &str) -> Option<u64> {
        let ordinal = name.strip_prefix(Self::PREFIX)?;
        if ordinal.is_empty() || !ordinal.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        ordinal.parse().ok()
    }
}
