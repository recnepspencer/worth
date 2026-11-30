//! The same installation, typed by another program it rosters.
use super::program_runtime::WorthQueryProgramRuntimeBacking;
use super::*;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use crate::equality_type_id::EqualityTypeId as TypeId;
use std::sync::Arc;
use worth_query_declaration::facade::application_program::{
    ApplicationProgramDefinition, ApplicationProgramOutputsShape,
};
use worth_query_installation::facade::{ApplicationSchema, WorthQueryInstalledApplicationProgram};

/// Whoever owns the one installed runtime a view reads through.
pub(in crate::domain_computation::primary_graph) trait InstalledRuntimeOwner<Schema>:
    Send + Sync
{
    fn installed_runtime(&self) -> &WorthQueryPrimaryGraphApplicationRuntime<Schema>;
}

impl<Schema: Send + Sync + 'static, Program: Send + Sync + 'static> InstalledRuntimeOwner<Schema>
    for WorthQueryProgramRuntimeBacking<Schema, Program>
{
    fn installed_runtime(&self) -> &WorthQueryPrimaryGraphApplicationRuntime<Schema> {
        self.runtime()
    }
}

impl<Schema, Program> WorthQueryProgramApplicationRuntime<Schema, Program>
where
    Schema: ApplicationSchema + Send + Sync + 'static,
    Program: Send + Sync + 'static,
{
    /// This installation typed by `Rostered`, when the Home rosters it. The
    /// view installs nothing: a branch still runs the program it activated.
    pub fn rostered_view<Rostered>(
        &self,
    ) -> Option<WorthQueryProgramApplicationRuntime<Schema, Rostered>>
    where
        Rostered: ApplicationProgramDefinition<Schema> + 'static,
        Rostered::Outputs: ApplicationProgramOutputsShape<Schema>,
    {
        let record = std::iter::once(&self.backing.initial)
            .chain(self.backing.supported.iter())
            .find(|record| record.answers_to(TypeId::of::<Rostered>()))?;
        let program = Arc::clone(&record.installed)
            .into_any()
            .downcast::<WorthQueryInstalledApplicationProgram<Schema, Rostered>>()
            .ok()?;
        let owner: Arc<dyn InstalledRuntimeOwner<Schema>> = self.backing.clone();
        Some(WorthQueryProgramApplicationRuntime {
            backing: Arc::new(WorthQueryProgramRuntimeBacking {
                runtime: None,
                view_of: Some(owner),
                workflow: None,
                program,
                connection_types: Rostered::Outputs::connection_types()
                    .into_iter()
                    .map(TypeId::from)
                    .collect(),
                initial: Arc::clone(record),
                supported: self.backing.supported.clone(),
            }),
        })
    }
}
