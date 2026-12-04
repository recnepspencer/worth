//! Sealed test doors over this module's private members.
use super::*;

impl WorthQueryApplicationConditionalPackageContract {
    #[doc(hidden)]
    pub fn target_for_test(&self) -> &WorthQueryConditionalNodeLocation {
        Self::target(self)
    }
}
