/// A retirement's inventory denial or the exact request that stopped reading it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryProgramSupportRetirementFailure {
    Durability(worth_query_execution_obligations::facade::query_obligations::QueryObligationDenial),
    Policy(worth_query_installation::facade::WorthQueryProgramSupportRetirementDenial),
    ReadExecution {
        stop: Result<
            crate::facade::WorthQueryProviderSessionDenialKind,
            crate::facade::WorthQueryProviderSessionControlStopKind,
        >,
        inventory:
            worth_query_installation::facade::WorthQueryProgramSupportPartialRetirementInventory,
    },
}

impl From<worth_query_installation::facade::WorthQueryProgramSupportRetirementDenial>
    for WorthQueryProgramSupportRetirementFailure
{
    fn from(
        denial: worth_query_installation::facade::WorthQueryProgramSupportRetirementDenial,
    ) -> Self {
        Self::Policy(denial)
    }
}
