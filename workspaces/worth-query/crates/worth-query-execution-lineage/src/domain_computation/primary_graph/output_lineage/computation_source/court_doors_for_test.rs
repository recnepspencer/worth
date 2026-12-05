//! Sealed test doors over this module's private members.
use super::*;

impl ComputationSourceEvidence {
    #[doc(hidden)]
    pub fn retain_facts_for_test(
        self,
        facts: impl Into<
            crate::domain_computation::primary_graph::application_attempt::fact::payload::FactPayload,
        >,
    ) -> super::super::RetainedSourceFacts {
        Self::retain_facts(self, facts)
    }
}

impl ComputationSourceEvidence {
    #[doc(hidden)]
    pub fn unavailable_for_test() -> Self {
        Self::unavailable()
    }
}
