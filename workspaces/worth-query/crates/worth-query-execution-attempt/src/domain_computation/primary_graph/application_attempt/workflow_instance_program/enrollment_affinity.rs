//! Bind the exact creator or successor request before any lineage observation.
use super::*;

impl<Schema, Operation, Input, Scope>
    WorthQueryCompleteApplicationReadSet<
        Schema,
        Operation,
        Input,
        Scope,
        WorthQueryProjectedApplicationMutation,
    >
{
    pub(super) fn admits_enrollment_input(&self, capability: [u8; 32], input: &[u8; 32]) -> bool {
        self.admission.installed_capability_identity() == Some(capability)
            && self.admission.governed_input_identity() == Some(input)
    }
}
