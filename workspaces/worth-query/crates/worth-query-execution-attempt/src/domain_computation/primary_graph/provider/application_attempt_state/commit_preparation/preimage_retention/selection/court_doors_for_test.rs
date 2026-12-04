//! Sealed test doors over this module's private members.
use super::*;

impl WorthQueryRetainedPreImageSelection {
    #[doc(hidden)]
    pub fn into_parts_for_test(self) -> (WorthQueryRetainedPreImage, usize) {
        Self::into_parts(self)
    }
}

impl WorthQueryObservedPreImageCandidate {
    #[doc(hidden)]
    pub fn locator_for_test(&self) -> &AspectFieldLocator {
        Self::locator(self)
    }
}
