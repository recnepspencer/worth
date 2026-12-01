//! The durable name of a modal gesture's World branch. The ordinal lets a
//! reopened Home identify gesture forks without a second catalog.

/// A request to allocate the reserved World name for a gesture fork.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorthQueryWorkspaceBranchName;

impl WorthQueryWorkspaceBranchName {
    const PREFIX: &str = "query-gesture-.";
    const MAXIMUM_LABEL: usize = 64;

    /// The reserved name family owned by workspace gestures.
    pub fn is_reserved(name: &str) -> bool {
        name.starts_with(Self::PREFIX)
    }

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

    pub(super) fn with_ordinals(&self, parent: u64, fork: u64) -> String {
        format!("{}{parent:x}.{fork:x}", Self::PREFIX)
    }

    /// The occurrence of the fork encoded in a workspace name.
    pub fn parse(name: &str) -> Option<u64> {
        let encoded = name.strip_prefix(Self::PREFIX)?;
        match encoded.split_once('.') {
            Some((parent, fork)) => {
                u64::from_str_radix(parent, 16).ok()?;
                u64::from_str_radix(fork, 16).ok()
            }
            None => encoded.parse().ok(),
        }
    }

    /// The source occurrence recorded in the name of a gesture fork.
    pub fn parent_ordinal(name: &str) -> Option<u64> {
        Self::parse(name)?;
        let (parent, _) = name.strip_prefix(Self::PREFIX)?.split_once('.')?;
        u64::from_str_radix(parent, 16).ok()
    }
}
