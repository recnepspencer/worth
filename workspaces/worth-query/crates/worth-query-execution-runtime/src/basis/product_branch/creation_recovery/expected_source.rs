//! Recover the exact expected source from live Query custody or its World row.
use super::*;
use crate::basis::WorthQueryProductBranchLease;
use crate::domain_computation::execution_runtime::product_world::WorthQueryProductRuntime;
use crate::domain_computation::primary_graph::application_contribution::request_execution::advancement::phase_custody::WorthQueryAdvancementPhase;
use worth_execution::ExecutionRequest;
use worth_runtime_world::facade::RuntimeWorldRecoveryRequestDenial as WorldDenial;

pub trait ProductBranchCreationRecoveryInternalPort: Sized {
    fn continue_with_expected_source(
        self,
        runtime: &WorthQueryProductRuntime,
        phase: &WorthQueryAdvancementPhase<'_>,
    ) -> Result<
        (
            WorthQueryProductBranchCreationContinuation,
            WorthQueryProductBranchLease,
        ),
        WorthQueryProductBranchCreationRecoveryFailure,
    >;
}

impl ProductBranchCreationRecoveryInternalPort for WorthQueryProductBranchCreationRecovery {
    fn continue_with_expected_source(
        mut self,
        runtime: &WorthQueryProductRuntime,
        phase: &WorthQueryAdvancementPhase<'_>,
    ) -> Result<
        (
            WorthQueryProductBranchCreationContinuation,
            WorthQueryProductBranchLease,
        ),
        WorthQueryProductBranchCreationRecoveryFailure,
    > {
        if self.runtime.fields().owner.owner_identity() != runtime.fields().owner.owner_identity() {
            return Err(WorthQueryProductBranchCreationRecoveryFailure {
                denial: WorthQueryProductBranchRecoveryDenial::ForeignRecovery,
                recovery: self,
            });
        }
        let execution = match phase
            .checked_execution_request_for(runtime)
            .and_then(|request| {
                request.consult().map_err(advancement_stop)?;
                Ok(request)
            }) {
            Ok(execution) => execution,
            Err(cause) => {
                return Err(WorthQueryProductBranchCreationRecoveryFailure {
                    denial: WorthQueryProductBranchRecoveryDenial::Execution(cause),
                    recovery: self,
                })
            }
        };
        let (source, components) = match self.expected_source.take() {
            Some(source) => (source.source, Some(source.components)),
            None => match self.readmit_original_expected_source(runtime, &execution) {
                Ok(source) => (source, None),
                Err(denial) => {
                    return Err(WorthQueryProductBranchCreationRecoveryFailure {
                        denial,
                        recovery: self,
                    });
                }
            },
        };
        match self.continue_in_advancement(phase) {
            Ok(outcome) => Ok((outcome, source)),
            Err(mut failure) => {
                if let Some(components) = components {
                    failure.recovery = failure.recovery.retain_expected_source(source, components);
                }
                Err(failure)
            }
        }
    }
}

impl WorthQueryProductBranchCreationRecovery {
    fn readmit_original_expected_source(
        &self,
        runtime: &WorthQueryProductRuntime,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<WorthQueryProductBranchLease, WorthQueryProductBranchRecoveryDenial> {
        let observation = match &self.effects {
            Some(effects) => effects.expected_head().clone(),
            None => self
                .recovery
                .reclaim_expected(execution, &self.handle)
                .map_err(|cause| match cause {
                    WorldDenial::Request(cause) => {
                        WorthQueryProductBranchRecoveryDenial::Execution(advancement_stop(cause))
                    }
                    WorldDenial::Recovery(cause) => map_recovery_denial(cause),
                })?,
        };
        runtime
            .lease_from_observation(observation)
            .map_err(|_| WorthQueryProductBranchRecoveryDenial::OriginalSourceUnavailable)
    }
}

use crate::domain_computation::primary_graph::application_contribution::execution_denial::advancement_scope_stop as advancement_stop;
