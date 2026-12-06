use super::{GlobalQueryInstallation, GlobalQueryInstallationDenial};
use crate::domain_computation::primary_graph::{
    bootstrap_publication::append_typed_rows,
    typed_bootstrap::{
        TypedBootstrapRows, WorthQueryApplicationEntitySeed, WorthQueryApplicationRelationSeed,
    },
    WorthQueryPrimaryGraphInstallationDenial,
};
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_relational::facade::transactions::WorkerIntentBatch;
use worth_runtime_world::facade::{GlobalRelationalWorld, SubstrateSeq, SubstrateWritePosture};

/// Typed records and relations for a Home's initial global state.
pub struct GlobalInitialState<'layout, S> {
    installation: &'layout GlobalQueryInstallation<S>,
    rows: TypedBootstrapRows,
}

impl<S: ApplicationSchema> GlobalInitialState<'_, S> {
    pub fn bind_entity<E>(
        &mut self,
        seed: WorthQueryApplicationEntitySeed<S, E>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        self.rows
            .bind_entity(&self.installation.layout, false, seed)
    }

    pub fn bind_relation<R, From, To>(
        &mut self,
        seed: WorthQueryApplicationRelationSeed<S, R, From, To>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        self.rows
            .bind_relation(&self.installation.layout, false, seed)
    }
}

impl<S: ApplicationSchema> GlobalQueryInstallation<S> {
    /// An interrupted opening without a published seed may retry the whole
    /// initialization. A recovered seed is never authored or applied again.
    pub fn initialize(
        &self,
        world: &GlobalRelationalWorld,
        request: &ExecutionRequest<'_, '_>,
        seed: impl FnOnce(
            &mut GlobalInitialState<'_, S>,
        ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial>,
    ) -> Result<(), GlobalQueryInstallationDenial> {
        use GlobalQueryInstallationDenial as Denial;
        let write = world
            .admit_write(SubstrateWritePosture::Live)
            .map_err(Denial::InitialCommit)?;
        if write.read().rev().sequence() != SubstrateSeq::default() {
            return Ok(());
        }
        let mut state = GlobalInitialState {
            installation: self,
            rows: TypedBootstrapRows::default(),
        };
        seed(&mut state).map_err(Denial::InitialState)?;
        let (batch, naming) = append_typed_rows(
            WorkerIntentBatch::new("global-initial-state"),
            state.rows.entity_rows,
            state.rows.relation_rows,
            &self.layout,
        )
        .map_err(Denial::InitialState)?;
        write
            .commit_with_naming(request, batch, request.allocation_policy(), naming)
            .map_err(Denial::InitialCommit)?
            .release()
            .map_err(Denial::InitialSnapshotRelease)?;
        Ok(())
    }
}
