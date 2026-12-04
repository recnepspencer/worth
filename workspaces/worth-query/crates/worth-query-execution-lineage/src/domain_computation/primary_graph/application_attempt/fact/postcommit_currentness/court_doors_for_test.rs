//! Sealed test doors over this module's private members.
use super::*;

impl OwnEffectOnReads {
    #[doc(hidden)]
    pub fn new_for_test(field0: OwnEffect) -> Self {
        Self(field0)
    }
}
