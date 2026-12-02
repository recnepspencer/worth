//! One-shot mutation execution methods on [`WorthQueryHostSession`], charging
//! seed reads and occupied-key probes cumulatively against one metered request
//! and never retrying a recovered commit of the current attempt.
use worth_execution::ExecutionAllocationPolicy;
use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityRequest,
    application_operation::{
        ApplicationCapabilityMutationBinding, ApplicationMutationBinding,
        ApplicationMutationIntent, ApplicationMutationScopeBinding,
        ApplicationMutationScopeResolution, NoApplicationMutationSource,
    },
    application_program::ApplicationProgramDefinition,
    application_schema::ApplicationSchema,
};
use worth_query_publication::facade::application_entry::{
    WorthQueryApplicationMutationOutcome, WorthQueryApplicationProgramMutationPreparation,
    WorthQueryApplicationRequestMutationDenial,
};

use super::auto_key::{durable_branch_seed_in_advancement, MAX_AUTO_KEY_PROBES};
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
            Err(WorthQuerySessionRunDenial::DomainDenied(denial))
        }
        WorthQueryApplicationMutationOutcome::AlreadyCommitted(receipt) => {
            Err(WorthQuerySessionRunDenial::AlreadyCommitted(receipt))
        }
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
        WorthQueryApplicationMutationOutcome::Commit(uncommitted) => {
            Err(WorthQuerySessionRunDenial::Uncommitted(uncommitted))
        }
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

fn clear_superseded_redo<S: ApplicationSchema, P, D, R>(
    session: &WorthQueryHostSession<'_, S, P>,
    request: &worth_execution::ExecutionRequest<'_, '_>,
    outcome: &WorthQueryApplicationMutationOutcome<D, R>,
) {
    if let WorthQueryApplicationMutationOutcome::Committed { receipt, .. } = outcome {
        let publication = receipt.committed_product_publication();
        crate::application_home::branch_catalog::release_superseded_redo_tip(
            session.home.environments(),
            request,
            publication.product_incarnation().ordinal(),
            publication.composite_commit().ordinal(),
        );
    }
}

pub(super) mod automatic;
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
            ApplicationMutationBinding<Schema, SourceExpectation = NoApplicationMutationSource>,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::Input: Clone + Send + Sync,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                Schema,
                <Intent::Binding as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
            >,
    {
        self.tapped_action::<Intent::Binding>(|session| {
            let scope = session.fresh_scope();
            let lease = session.open_lease(&scope).map_err(|cause| {
                WorthQuerySessionRunDenial::Request(
                    WorthQueryApplicationRequestMutationDenial::ExecutionRequest(cause),
                )
            })?;
            let principal = session.call_principal();
            let request = session.request_as(&principal, &scope);
            let outcome = request
                .advanced()
                .mutate(intent)
                .without_source()
                .idempotency(idempotency_key)
                .execute_in_program(
                    session.home.runtime(),
                    ExecutionAllocationPolicy::Execution(&lease),
                )
                .map_err(WorthQuerySessionRunDenial::Request)?;
            clear_superseded_redo(
                session,
                &worth_execution::ExecutionRequest::leased(&lease),
                &outcome,
            );
            map_mutation_outcome(outcome)
        })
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
        >,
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
        self.tapped_action::<Intent::Binding>(|session| {
            let scope = session.fresh_scope();
            let lease = session.open_lease(&scope).map_err(|cause| {
                WorthQuerySessionRunDenial::Request(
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
                                WorthQuerySessionRunDenial::Request(
                                    WorthQueryApplicationRequestMutationDenial::ProductSelection(cause),
                                )
                            },
                        )?;
                    let principal = session.call_principal();
                    let request = session.request_as(&principal, &scope);
                    for probe in 0..MAX_AUTO_KEY_PROBES {
                        let key =
                            <Intent::Binding as ApplicationMutationBinding<Schema>>::IdempotencyKey::derive_auto_key(
                                seed, probe,
                            );
                        let mut staged = request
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
                            .map_err(WorthQuerySessionRunDenial::Request)?;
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
                                if matches!(
                                    committed,
                                    WorthQueryApplicationMutationOutcome::IdempotencyIntentDrift
                                ) {
                                    continue;
                                }
                                clear_superseded_redo(
                                    session,
                                    &worth_execution::ExecutionRequest::leased(&lease),
                                    &committed,
                                );
                                return map_mutation_outcome(committed);
                            }
                        }
                    }
                    Err(WorthQuerySessionRunDenial::AutoIdempotencyKeysExhausted)
                })
                .map_err(|cause| {
                    WorthQuerySessionRunDenial::Request(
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
        >,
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
        self.tapped_action::<Intent::Binding>(|session| {
            let scope = session.fresh_scope();
            let lease = session.open_lease(&scope).map_err(|cause| {
                WorthQuerySessionRunDenial::Request(
                    WorthQueryApplicationRequestMutationDenial::ExecutionRequest(cause),
                )
            })?;
            let principal = session.call_principal();
            let request = session.request_as(&principal, &scope);
            let outcome = request
                .advanced()
                .mutate(intent)
                .without_source()
                .idempotency(idempotency_key)
                .execute_capability_in_program(
                    session.home.runtime(),
                    ExecutionAllocationPolicy::Execution(&lease),
                )
                .map_err(WorthQuerySessionRunDenial::Request)?;
            clear_superseded_redo(
                session,
                &worth_execution::ExecutionRequest::leased(&lease),
                &outcome,
            );
            map_mutation_outcome(outcome)
        })
    }
}
