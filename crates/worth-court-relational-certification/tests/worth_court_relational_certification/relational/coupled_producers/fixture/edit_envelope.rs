//! Prepare real authored prefixes and their coupled participants.
use super::*;

impl World {
    pub fn prepare(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        assembly: &dyn RelationalAuthoredCoupledProducerAssembly,
    ) -> Result<ValidatedRelationalProposal, TransactionCommitError> {
        let owners = self.runtime.readmit_edit_coupled_owners(
            execution,
            &self.installed,
            &self.basis(),
            self.source,
        )?;
        self.prepare_with_owners(execution, owners, None, assembly)
    }
    /// Prepare an edit envelope: the authored prefix edits `source`, and
    /// Native admits `later` as the sources of the authored stages after it.
    pub fn prepare_stages(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        later: &[EntityId],
        assembly: &dyn RelationalAuthoredCoupledProducerAssembly,
    ) -> Result<ValidatedRelationalProposal, TransactionCommitError> {
        let owners = self.runtime.readmit_edit_coupled_stage_owners(
            execution,
            &self.installed,
            &self.basis(),
            self.source,
            later,
        )?;
        self.prepare_with_owners(execution, owners, None, assembly)
    }
    pub(super) fn prepare_with_owners(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        owners: RelationalAuthoredCoupledOwners,
        prefix: Option<WorkerIntentBatch>,
        assembly: &dyn RelationalAuthoredCoupledProducerAssembly,
    ) -> Result<ValidatedRelationalProposal, TransactionCommitError> {
        let mut tx = begin_main_transaction(&self.runtime);
        let edit = if self.optional_struct_only {
            WorkerIntentBatch::new("summary-source-edit").push(MutationIntent::Entity(
                EntityMutationIntent::UpdateFields(UpdateEntityFieldsIntent {
                    entity_id: self.source,
                    fields: string_aspect_field_patch([(
                        aspect_key("summary"),
                        field_key("title"),
                        "edited-source",
                    )])
                    .into(),
                }),
            ))
        } else {
            update(self.source, "edited-source")
        };
        tx.push_batch(edit, execution.allocation_policy()).unwrap();
        if let Some(prefix) = prefix {
            tx.push_batch(prefix, execution.allocation_policy())
                .unwrap();
        }
        let tx = tx.bind_authored_coupled_producers(&self.installed, owners, None)?;
        self.runtime
            .preparation_port()
            .prepare_authored_coupled_transaction(execution, tx, assembly)?
            .expect("completed real assembly")
            .validate(execution, &self.runtime)
    }
}
