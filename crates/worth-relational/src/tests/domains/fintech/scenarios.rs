use super::fixture::FintechWorld;

#[derive(Clone, Copy)]
pub(super) enum FintechScenario {
    SmokeBook,
    CheckpointRecoverySmokeBook,
    PersistedSmokeBook,
    HistoricalVisibility,
    IntradayRisk,
    LateTradeCorrection,
}

pub(super) fn setup_world_for(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    scenario: FintechScenario,
) -> FintechWorld {
    match scenario {
        FintechScenario::SmokeBook => FintechWorld::setup_world(execution),
        FintechScenario::CheckpointRecoverySmokeBook => FintechWorld::setup_world(execution),
        FintechScenario::PersistedSmokeBook => FintechWorld::setup_persisted_world(execution),
        FintechScenario::HistoricalVisibility => FintechWorld::setup_world(execution),
        FintechScenario::IntradayRisk => FintechWorld::setup_world(execution),
        FintechScenario::LateTradeCorrection => FintechWorld::setup_world(execution),
    }
}
