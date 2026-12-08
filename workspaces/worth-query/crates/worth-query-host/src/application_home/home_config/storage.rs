use worth_query_declaration::facade::{
    application_program::ApplicationProgramDefinition,
    application_schema::ApplicationSchemaComposition,
};
use worth_query_execution::facade::application_contribution::WorthQueryApplicationContributionTuple;
use worth_store_application::StorageBudgetEnvelope;

use super::WorthQueryHomeConfig;

impl<Schema, Program> WorthQueryHomeConfig<'_, Schema, Program>
where
    Schema: ApplicationSchemaComposition,
    Program: ApplicationProgramDefinition<Schema>,
    Program::Contributions: WorthQueryApplicationContributionTuple<Schema>,
{
    /// Set the validated physical storage budget for a Directory Home.
    pub fn with_storage_budget(mut self, budget: StorageBudgetEnvelope) -> Self {
        self.storage_budget = budget;
        self
    }
}
