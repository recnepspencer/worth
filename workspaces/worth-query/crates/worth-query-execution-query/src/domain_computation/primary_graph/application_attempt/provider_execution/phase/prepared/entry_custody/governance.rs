//! Installed readmission and binding custody for all governance commits.
#![deny(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use super::*;
use crate::domain_computation::primary_graph::WorthQueryAdvancementDenialCommitExt as _;
use worth_query_execution_attempt::facade::primary_graph::application_attempt::governance_materialization::{
    DirectDenial, GovernanceLifecycleKind, GovernanceLifecycleProgram,
};
use worth_query_execution_contracts::facade::WorthQueryAdvancementDenial;
use worth_query_execution_runtime::facade::ports::AdvancementPhaseInternalPort as _;

/// Installed entry follows proof of program membership in the composition root.
/// Direct entry checks the operation's publication posture in this runtime.
#[derive(Clone, Copy)]
pub enum GovernanceCommitEntrance {
    Direct,
    Installed,
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn compare_and_commit_governance<K: GovernanceLifecycleKind, Operation, Input, Scope>(
        &self,
        program: GovernanceLifecycleProgram<K, Schema, Operation, Input, Scope>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
        entrance: GovernanceCommitEntrance,
    ) -> K::Outcome
    where
        Operation: 'static,
        Input: Clone + Send + Sync + 'static,
    {
        let entry = match self.validate_commit_program(program) {
            Ok(entry) => entry,
            Err(outcome) => return outcome,
        };
        let request = entry.request_scope().clone();
        let mut pending = Some(entry);
        let outcome = self.with_application_advancement(&request, |phase| {
            let execution = phase
                .execution_request_for(&self.runtime.product_runtime)
                .map_err(WorthQueryAdvancementDenial::from)?;
            // FnOnce owns the only path that moves the candidate. Leave it in
            // place until request opening and its execution request succeed.
            let Some(entry) = pending.take() else {
                return Ok(K::advancement_result_lost(
                    WorthQueryApplicationCommitOutcome::Denied(
                        WorthQueryApplicationCommitDenial::provider_rejected(
                            DenialStage::ProviderCommit,
                        ),
                    ),
                ));
            };
            let direct_denial = match entrance {
                GovernanceCommitEntrance::Direct => {
                    self.direct_operation_commit_denial::<Operation>()
                }
                GovernanceCommitEntrance::Installed => None,
            };
            let direct_denial = match (K::DIRECT_DENIAL, direct_denial) {
                (DirectDenial::DirectOnly, Some(denial)) => {
                    let (_, binding) = entry.program.into_governance_commit_parts();
                    return Ok(K::outcome(
                        WorthQueryApplicationCommitOutcome::Denied(denial),
                        binding,
                    ));
                }
                (_, denial) => denial,
            };
            let entry = match entry.in_advancement(&phase) {
                Ok(entry) => entry,
                Err(outcome) => return Ok(outcome),
            };
            Ok(entry.compare_and_commit_governance_for_program(
                &execution,
                idempotency,
                direct_denial,
            ))
        });
        match outcome.and_then(std::convert::identity) {
            Ok(outcome) => outcome,
            Err(cause) => match pending {
                Some(entry) => entry.refuse_advancement(cause),
                None => K::advancement_result_lost(cause.into_commit_outcome()),
            },
        }
    }

    pub fn commit_installed_governance_in_advancement<
        K: GovernanceLifecycleKind,
        Operation,
        Input,
        Scope,
    >(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        program: GovernanceLifecycleProgram<K, Schema, Operation, Input, Scope>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
    ) -> K::Outcome
    where
        Input: Clone + Send + Sync + 'static,
    {
        let execution = match phase.execution_request_for(&self.runtime.product_runtime) {
            Ok(execution) => execution,
            Err(cause) => {
                let (_, binding) = program.into_governance_commit_parts();
                return K::outcome(
                    WorthQueryAdvancementDenial::from(cause).into_commit_outcome(),
                    binding,
                );
            }
        };
        self.compare_and_commit_governance_with_request(&execution, phase, program, idempotency)
    }

    fn compare_and_commit_governance_with_request<
        K: GovernanceLifecycleKind,
        Operation,
        Input,
        Scope,
    >(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,
        program: GovernanceLifecycleProgram<K, Schema, Operation, Input, Scope>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
    ) -> K::Outcome
    where
        Input: Clone + Send + Sync + 'static,
    {
        let entry = match self.validate_commit_program_in_advancement(phase, program) {
            Ok(entry) => entry,
            Err(outcome) => return outcome,
        };
        entry.compare_and_commit_governance_for_program(execution, idempotency, None)
    }
}

impl<Schema: ApplicationSchema, K: GovernanceLifecycleKind, Operation, Input, Scope>
    CurrentCommitProgram<
        '_,
        '_,
        '_,
        Schema,
        GovernanceLifecycleProgram<K, Schema, Operation, Input, Scope>,
    >
{
    pub(super) fn compare_and_commit_governance_for_program(
        self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
        direct_denial: Option<WorthQueryApplicationCommitDenial>,
    ) -> K::Outcome
    where
        Input: Clone + Send + Sync + 'static,
    {
        let Self {
            application,
            program,
            phase,
        } = self;
        let (program, binding) = program.into_governance_commit_parts();
        if let Some(denial) = direct_denial {
            return K::outcome(WorthQueryApplicationCommitOutcome::Denied(denial), binding);
        }
        let currentness = match K::currentness(&binding) {
            WorthQueryElevationCommitCurrentness::None => None,
            governed => Some(governed),
        };
        let outcome = CurrentCommitProgram {
            application,
            program,
            phase,
        }
        .compare_and_commit_application_inner_with_currentness(
            execution,
            idempotency,
            currentness,
            crate::facade::runtime::ExecutionAllocationPolicy::SystemAllocation,
        );
        K::outcome(outcome, binding)
    }
}
