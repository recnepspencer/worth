//! Sealed test doors over this module's private members.
use super::*;
use crate::domain_computation::primary_graph::application_attempt::fact::payload::FactPayload;

impl RebasedSourceFacts {
    #[doc(hidden)]
    pub fn retain_exact_for_test(&self) -> Option<FactPayload> {
        Self::retain_exact(self)
    }
}
