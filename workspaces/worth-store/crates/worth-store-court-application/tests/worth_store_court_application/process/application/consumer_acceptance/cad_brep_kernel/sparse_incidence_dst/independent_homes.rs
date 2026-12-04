//! Two independent live Directory Homes with the same deterministic inputs.
use super::super::super::{open_with, WorldHome};
use crate::workload;
use std::path::Path;
use worth_execution::ExecutionRequest;
use worth_relational::facade::config::{RelationalRuntimeProfile, ResidencyBudget};
use worth_relational::facade::symbols::ClientKeySymbolPolicy;

pub(super) fn open(
    path: &Path,
    budget: ResidencyBudget,
    bootstrap: bool,
    execution: &ExecutionRequest<'_, '_>,
) -> WorldHome {
    // Identical raw keys remove symbol reservations from rejected discovery
    // rounds from the byte comparison. The separate edit court uses the
    // default interned policy.
    let builder = workload::runtime_builder(crate::schema_transition::SOURCE)
        .profile(RelationalRuntimeProfile::AiWorkflow)
        .client_key_symbol_policy(ClientKeySymbolPolicy::Disabled)
        .residency_budget(budget);
    open_with(path, builder, bootstrap, execution)
}

pub(super) fn assert_artifacts(
    execution: &ExecutionRequest<'_, '_>,
    cold: &WorldHome,
    hydrated: &WorldHome,
) {
    let cold = workload::artifacts_of(execution, cold.home.relational().runtime());
    let hydrated = workload::artifacts_of(execution, hydrated.home.relational().runtime());
    assert_eq!(cold.len(), hydrated.len());
    for (position, (cold, hydrated)) in cold.iter().zip(&hydrated).enumerate() {
        assert!(
            cold == hydrated,
            "canonical commit bytes at position {}",
            position + 1
        );
    }
}
