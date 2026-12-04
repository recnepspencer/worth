use crate::domain_computation::application_contract_admission::{
    application_contract_exactly_matches_program_targets, graph_reads_exactly_match_targets,
};
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial;
use worth_query_installation::facade::{
    ApplicationOperationDecisionReadTarget, ApplicationOperationProgramTarget,
    WorthQueryCompiledApplicationOperationContracts,
};

pub(super) fn require_lifecycle_contract(
    installed: &WorthQueryCompiledApplicationOperationContracts,
    reads: &[ApplicationOperationDecisionReadTarget],
    effects: &[ApplicationOperationProgramTarget],
    mismatch: WorthQueryApplicationAttemptDenialKind,
    operation: &str,
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    if graph_reads_exactly_match_targets(installed.graph_reads(), reads)
        && application_contract_exactly_matches_program_targets(installed, effects)
    {
        Ok(())
    } else {
        Err(super::effect_validation::denial(mismatch, operation))
    }
}
