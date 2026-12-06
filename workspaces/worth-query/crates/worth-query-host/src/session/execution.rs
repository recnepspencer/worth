//! One-shot mutation execution methods on [`WorthQueryHostSession`], charging
//! seed reads and occupied-key probes cumulatively against one metered request
//! and never retrying a recovered commit of the current attempt.
use worth_execution::ExecutionAllocationPolicy;
use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityRequest,
    application_operation::{
        ApplicationCapabilityMutationBinding, ApplicationMutationBinding,
        ApplicationMutationIntent, ApplicationMutationScopeBinding,
        ApplicationMutationScopeResolution, BranchedMutationBinding, NoApplicationMutationSource,
    },
    application_program::ApplicationProgramDefinition,
    application_schema::ApplicationSchema,
};
use worth_query_publication::facade::application_entry::{
    WorthQueryApplicationMutationOutcome, WorthQueryApplicationProgramMutationPreparation,
    WorthQueryApplicationRequestMutationDenial, WorthQueryApplicationRetainedMutationOutcome,
};

use super::auto_key::durable_branch_seed_in_advancement;
use super::{
    WorthQueryAutoIdempotencyKey, WorthQueryHostSession, WorthQuerySessionCommit,
    WorthQuerySessionRunDenial,
};

pub(super) fn map_mutation_outcome<D, R>(
    outcome: WorthQueryApplicationMutationOutcome<D, R>,
) -> Result<WorthQuerySessionCommit<R>, WorthQuerySessionRunDenial<D>> {
    match outcome {
        WorthQueryApplicationMutationOutcome::Committed { receipt, result } => {
            Ok(WorthQuerySessionCommit { receipt, result })
        }
        WorthQueryApplicationMutationOutcome::DomainDenied(denial) => {
            Err(WorthQuerySessionRunDenial::DomainDenied(Box::new(denial)))
        }
        WorthQueryApplicationMutationOutcome::AlreadyCommitted(receipt) => Err(
            WorthQuerySessionRunDenial::AlreadyCommitted(Box::new(receipt)),
        ),
        WorthQueryApplicationMutationOutcome::RecoveredCommitted(receipt) => {
            Err(WorthQuerySessionRunDenial::RecoveredCommitted(receipt))
        }
        WorthQueryApplicationMutationOutcome::IdempotencyIntentDrift => {
            Err(WorthQuerySessionRunDenial::IdempotencyIntentDrift)
        }
        WorthQueryApplicationMutationOutcome::Cancelled => {
            Err(WorthQuerySessionRunDenial::Cancelled)
        }
        WorthQueryApplicationMutationOutcome::DeadlineExceeded => {
            Err(WorthQuerySessionRunDenial::DeadlineExceeded)
        }
        WorthQueryApplicationMutationOutcome::Commit(uncommitted) => Err(
            WorthQuerySessionRunDenial::Uncommitted(Box::new(uncommitted)),
        ),
    }
}

/// Only pre-submission settlement (from `prepare` before `commit` runs) proves
/// an existing prior entry owns the key; `RecoveredCommitted` after `commit` is
/// NEVER treated as an occupied collision to retry.
fn is_pre_submission_occupied<D, R>(outcome: &WorthQueryApplicationMutationOutcome<D, R>) -> bool {
    matches!(
        outcome,
        WorthQueryApplicationMutationOutcome::AlreadyCommitted(_)
            | WorthQueryApplicationMutationOutcome::RecoveredCommitted(_)
            | WorthQueryApplicationMutationOutcome::IdempotencyIntentDrift
    )
}

fn is_auto_key_drift<D, R>(outcome: &WorthQueryApplicationMutationOutcome<D, R>) -> bool {
    use worth_query_execution::facade::primary_graph::{
        WorthQueryApplicationCommitDenialKind, WorthQueryApplicationUncommitted,
    };
    match outcome {
        WorthQueryApplicationMutationOutcome::IdempotencyIntentDrift => true,
        WorthQueryApplicationMutationOutcome::Commit(WorthQueryApplicationUncommitted::Denied(
            cause,
        )) => cause.kind() == WorthQueryApplicationCommitDenialKind::IdempotencyIntentDrift,
        _ => false,
    }
}

impl<S: ApplicationSchema, P> WorthQueryHostSession<'_, S, P> {
    pub(crate) fn settle_commit(
        &self,
        phase: &super::WorthQueryAdvancementPhase<'_>,
        receipt: &worth_query_execution::facade::primary_graph::WorthQueryApplicationCommitReceipt,
    ) {
        self.settle_commit_with_label(phase, receipt, None);
    }

    pub(super) fn settle_commit_with_label(
        &self,
        phase: &super::WorthQueryAdvancementPhase<'_>,
        receipt: &worth_query_execution::facade::primary_graph::WorthQueryApplicationCommitReceipt,
        label: Option<crate::application_home::branch_catalog::HomeUndoStepLabel>,
    ) {
        crate::application_home::branch_catalog::settle_commit(
            self,
            phase,
            receipt,
            label.or_else(|| self.settings.take_step_label()),
        );
        self.report_settled_commit(receipt);
    }

    pub(super) fn settle_mutation<D, R>(
        &self,
        phase: &super::WorthQueryAdvancementPhase<'_>,
        outcome: &WorthQueryApplicationMutationOutcome<D, R>,
    ) {
        if let WorthQueryApplicationMutationOutcome::Committed { receipt, .. } = outcome {
            self.settle_commit(phase, receipt);
        }
    }

    pub(super) fn with_commit_phase<R>(
        &self,
        scope: &worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
        call: impl FnOnce(&super::WorthQueryAdvancementPhase<'_>) -> R,
    ) -> Result<R, super::WorthQueryAdvancementDenial> {
        let lease = self.open_lease(scope)?;
        self.home
            .graph_runtime()
            .with_funded_application_completion(
                scope,
                ExecutionAllocationPolicy::Execution(&lease),
                |phase| call(&phase),
            )
    }
}

pub(super) mod automatic;
pub(super) mod outcome;
pub(super) mod pin;
impl<Schema, Program> WorthQueryHostSession<'_, Schema, Program>
where
    Schema: ApplicationSchema,
    Program: ApplicationProgramDefinition<Schema>,
{
    /// Runs a sourceless program mutation with an explicit caller idempotency key.
    pub fn run_with_key<Intent>(
        &self,
        intent: Intent,
        idempotency_key: &<Intent::Binding as ApplicationMutationBinding<Schema>>::IdempotencyKey,
    ) -> Result<
        WorthQuerySessionCommit<<Intent::Binding as ApplicationMutationBinding<Schema>>::Result>,
        WorthQuerySessionRunDenial<<Intent::Binding as ApplicationMutationBinding<Schema>>::Denial>,
    >
    where
        Intent: ApplicationMutationIntent<Schema> + Clone + Send + Sync,
        Intent::Binding:
            BranchedMutationBinding<Schema, SourceExpectation = NoApplicationMutationSource>,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::Input: Clone + Send + Sync,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                Schema,
                <Intent::Binding as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
            >,
    {
        self.observe_mutation::<Intent::Binding, _>(
            crate::application_home::diagnostics::TransactionKind::Action,
            crate::session::write_refusal::run,
            |session| {
                let scope = session.fresh_scope();
                let principal = session.call_principal();
                let request = session.request_as(&principal, &scope);
                let lease = session.open_lease(&scope).map_err(|cause| {
                    WorthQuerySessionRunDenial::from(
                        WorthQueryApplicationRequestMutationDenial::ExecutionRequest(cause),
                    )
                })?;
                let outcome = request
                    .advanced()
                    .mutate(intent)
                    .without_source()
                    .idempotency(idempotency_key)
                    .execute_in_program_with_settlement(
                        session.home.runtime(),
                        ExecutionAllocationPolicy::Execution(&lease),
                        |phase, receipt| session.settle_commit(phase, receipt),
                    )
                    .into_outcome()
                    .map_err(WorthQuerySessionRunDenial::from)?;
                map_mutation_outcome(outcome)
            },
        )
    }

    /// Runs a capability-governed sourceless program mutation with a
    /// deterministic, restart-safe auto idempotency key under one metered request.
    pub fn run_governed<Intent>(
        &self,
        intent: Intent,
    ) -> Result<
        WorthQuerySessionCommit<<Intent::Binding as ApplicationMutationBinding<Schema>>::Result>,
        WorthQuerySessionRunDenial<<Intent::Binding as ApplicationMutationBinding<Schema>>::Denial>,
    >
    where
        Intent: ApplicationMutationIntent<Schema> + Clone + Send + Sync,
        Intent::Binding: ApplicationCapabilityMutationBinding<
            Schema,
            SourceExpectation = NoApplicationMutationSource,
        > + BranchedMutationBinding<Schema>,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::Input: Clone
            + Send
            + Sync
            + ApplicationCapabilityRequest<
                Schema,
                <Intent::Binding as ApplicationCapabilityMutationBinding<Schema>>::Capability,
                Scope = <<Intent::Binding as ApplicationMutationBinding<
                    Schema,
                >>::ScopeBinding as ApplicationMutationScopeBinding<Schema>>::Scope,
            >,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::IdempotencyKey:
            WorthQueryAutoIdempotencyKey,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                Schema,
                <Intent::Binding as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
            >,
{
        self.observe_mutation::<Intent::Binding, _>(crate::application_home::diagnostics::TransactionKind::Action, crate::session::write_refusal::run, |session| {
            let keys = session.home.auto_key_claims().claim()
                .ok_or(WorthQuerySessionRunDenial::AutoIdempotencyKeysExhausted)?;
            let scope = session.fresh_scope();
            let lease = session.open_lease(&scope).map_err(|cause| {
                WorthQuerySessionRunDenial::from(
                    WorthQueryApplicationRequestMutationDenial::ExecutionRequest(cause),
                )
            })?;
            let allocation = ExecutionAllocationPolicy::Execution(&lease);
            let graph = session.home.graph_runtime();
            graph
                .with_funded_application_completion(&scope, allocation, |phase| {
                    let seed =
                        durable_branch_seed_in_advancement(graph, session.settings.branch, &phase).map_err(
                            |cause| {
                                WorthQuerySessionRunDenial::from(
                                    WorthQueryApplicationRequestMutationDenial::ProductSelection(cause),
                                )
                            },
                        )?;
                    let principal = session.call_principal();
                    let request = session.request_as(&principal, &scope);
                    for probe in keys.probes() {
                        let key =
                            <Intent::Binding as ApplicationMutationBinding<Schema>>::IdempotencyKey::derive_auto_key(
                                seed, probe,
                            );
                        let staged = request
                            .advanced()
                            .mutate(intent.clone())
                            .without_source()
                            .idempotency(&key);
                        let prepared = staged
                            .prepare_capability_in_program_in_advancement(
                                &phase,
                                session.home.runtime(),
                                allocation,
                            )
                            .map_err(WorthQuerySessionRunDenial::from)?;
                        match prepared {
                            WorthQueryApplicationProgramMutationPreparation::Settled(outcome)
                                if is_pre_submission_occupied(&outcome) =>
                            {
                                continue;
                            }
                            WorthQueryApplicationProgramMutationPreparation::Settled(outcome) => {
                                return map_mutation_outcome(outcome);
                            }
                            WorthQueryApplicationProgramMutationPreparation::Prepared(candidate) => {
                                let committed = candidate
                                    .commit_report_in_advancement(&phase, allocation)
                                    .into_outcome();
                                if is_auto_key_drift(&committed) {
                                    continue;
                                }
                                session.settle_mutation(&phase, &committed);
                                return map_mutation_outcome(committed);
                            }
                        }
                    }
                    Err(WorthQuerySessionRunDenial::AutoIdempotencyKeysExhausted)
                })
                .map_err(|cause| {
                    WorthQuerySessionRunDenial::from(
                        WorthQueryApplicationRequestMutationDenial::ExecutionRequest(cause),
                    )
                })?
        })
    }

    /// Runs a capability-governed sourceless program mutation with an explicit key.
    pub fn run_governed_with_key<Intent>(
        &self,
        intent: Intent,
        idempotency_key: &<Intent::Binding as ApplicationMutationBinding<Schema>>::IdempotencyKey,
    ) -> Result<
        WorthQuerySessionCommit<<Intent::Binding as ApplicationMutationBinding<Schema>>::Result>,
        WorthQuerySessionRunDenial<<Intent::Binding as ApplicationMutationBinding<Schema>>::Denial>,
    >
    where
        Intent: ApplicationMutationIntent<Schema> + Clone + Send + Sync,
        Intent::Binding: ApplicationCapabilityMutationBinding<
            Schema,
            SourceExpectation = NoApplicationMutationSource,
        > + BranchedMutationBinding<Schema>,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::Input: Clone
            + Send
            + Sync
            + ApplicationCapabilityRequest<
                Schema,
                <Intent::Binding as ApplicationCapabilityMutationBinding<Schema>>::Capability,
                Scope = <<Intent::Binding as ApplicationMutationBinding<
                    Schema,
                >>::ScopeBinding as ApplicationMutationScopeBinding<Schema>>::Scope,
            >,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                Schema,
                <Intent::Binding as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
            >,
{
        self.observe_mutation::<Intent::Binding, _>(
            crate::application_home::diagnostics::TransactionKind::Action,
            crate::session::write_refusal::run,
            |session| {
                let scope = session.fresh_scope();
                let principal = session.call_principal();
                let request = session.request_as(&principal, &scope);
                let lease = session.open_lease(&scope).map_err(|cause| {
                    WorthQuerySessionRunDenial::from(
                        WorthQueryApplicationRequestMutationDenial::ExecutionRequest(cause),
                    )
                })?;
                let outcome = request
                    .advanced()
                    .mutate(intent)
                    .without_source()
                    .idempotency(idempotency_key)
                    .execute_capability_in_program_with_settlement(
                        session.home.runtime(),
                        ExecutionAllocationPolicy::Execution(&lease),
                        |phase, receipt| session.settle_commit(phase, receipt),
                    )
                    .map_err(WorthQuerySessionRunDenial::from)?;
                map_mutation_outcome(outcome)
            },
        )
    }
}
