//! Durable idempotency settlement for published record mutations.
use super::{Arc, RecordPublicationDirector};

impl RecordPublicationDirector {
    pub(in crate::physical_runtime) fn persist_mutation_terminal(
        &self,
        terminal: &crate::physical_runtime::PhysicalMutationTerminalFact,
    ) -> Result<(), crate::physical_runtime::durability::PhysicalMutationTerminalizationDenial>
    {
        match terminal {
            crate::physical_runtime::PhysicalMutationTerminalFact::Completed(fact) => {
                self.idempotency.record_completed(Arc::clone(fact))
            }
            crate::physical_runtime::PhysicalMutationTerminalFact::ProvenNoEffect(_) => Ok(()),
            crate::physical_runtime::PhysicalMutationTerminalFact::Indeterminate(fate) => {
                self.idempotency.record_indeterminate(fate.clone())
            }
        }
    }
}
