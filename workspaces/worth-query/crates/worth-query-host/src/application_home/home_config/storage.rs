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
    /// Set a Home's blob staging quota and the Directory Home's physical storage budget.
    pub fn with_storage_budget(mut self, budget: StorageBudgetEnvelope) -> Self {
        self.storage_budget = budget;
        self
    }
}
