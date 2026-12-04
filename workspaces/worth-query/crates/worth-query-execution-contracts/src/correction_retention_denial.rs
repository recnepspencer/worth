//! Causes from the actual owners participating in correction retention.
#[derive(Debug)]
pub enum WorthQueryCorrectionRetentionDenial {
    Material(worth_query_execution_obligations::facade::aftermath::correction_material::QueryCorrectionMaterialDenial),
    ProgramSupport(worth_query_execution_obligations::facade::query_obligations::QueryObligationDenial),
    World(worth_runtime_world::facade::RuntimeWorldServiceDenial<worth_runtime_world::facade::WorldReadmissionDenial>),
}
impl From<worth_query_execution_obligations::facade::aftermath::correction_material::QueryCorrectionMaterialDenial> for WorthQueryCorrectionRetentionDenial {
    fn from(cause: worth_query_execution_obligations::facade::aftermath::correction_material::QueryCorrectionMaterialDenial) -> Self { Self::Material(cause) }
}
impl From<worth_query_execution_obligations::facade::query_obligations::QueryObligationDenial>
    for WorthQueryCorrectionRetentionDenial
{
    fn from(
        cause: worth_query_execution_obligations::facade::query_obligations::QueryObligationDenial,
    ) -> Self {
        Self::ProgramSupport(cause)
    }
}
