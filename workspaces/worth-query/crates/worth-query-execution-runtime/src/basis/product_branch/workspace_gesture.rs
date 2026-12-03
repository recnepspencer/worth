//! The request to create a branch for a modal gesture.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorthQueryWorkspaceGestureFork;

impl WorthQueryWorkspaceGestureFork {
    const MAXIMUM_LABEL: usize = 64;

    /// A nonblank label of at most 64 ASCII letters, digits, spaces, `_` or `-`.
    pub fn valid_label(label: &str) -> bool {
        label.len() <= Self::MAXIMUM_LABEL
            && !label.trim().is_empty()
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b' ' | b'_' | b'-'))
    }
}
