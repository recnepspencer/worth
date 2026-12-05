//! One metered preparation loop for automatic-key publication and dry-run.
use super::*;

type AutoMutationResult<S, B> = Result<
    WorthQueryApplicationRetainedMutationOutcome<
        <B as ApplicationMutationBinding<S>>::Denial,
        <B as ApplicationMutationBinding<S>>::Result,
    >,
    WorthQuerySessionRunDenial<<B as ApplicationMutationBinding<S>>::Denial>,
>;

pub(in crate::session) enum AutoMutationMode {
    Publish,
    Pin,
    DryRun,
}

impl<Schema, Program> WorthQueryHostSession<'_, Schema, Program>
where
    Schema: ApplicationSchema,
    Program: ApplicationProgramDefinition<Schema>,
{
    /// Runs a sourceless program mutation with a deterministic, restart-safe
    /// auto idempotency key derived from canonical durable branch state,
    /// charging cumulative work across seed read and probes to one request.
    pub fn run<Intent>(
        &self,
        intent: Intent,
    ) -> Result<
        WorthQuerySessionCommit<<Intent::Binding as ApplicationMutationBinding<Schema>>::Result>,
        WorthQuerySessionRunDenial<<Intent::Binding as ApplicationMutationBinding<Schema>>::Denial>,
    >
    where
        Intent: ApplicationMutationIntent<Schema> + Clone + Send + Sync,
        Intent::Binding:
            ApplicationMutationBinding<Schema, SourceExpectation = NoApplicationMutationSource>,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::Input: Clone + Send + Sync,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::IdempotencyKey:
            WorthQueryAutoIdempotencyKey,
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
                map_mutation_outcome(
                    session
                        .advance_auto_intent(intent, AutoMutationMode::Publish)?
                        .into_mutation_outcome(),
                )
            },
        )
    }

    /// Run a sourceless intent through Query and Native preparation and discard
    /// the candidate before World opens a publication.
    pub fn dry_run<Intent>(
        &self,
        intent: Intent,
    ) -> Result<
        crate::session::compute::WorthQueryDryRunReceipt,
        WorthQuerySessionRunDenial<<Intent::Binding as ApplicationMutationBinding<Schema>>::Denial>,
    >
    where
        Intent: ApplicationMutationIntent<Schema> + Clone + Send + Sync,
        Intent::Binding:
            ApplicationMutationBinding<Schema, SourceExpectation = NoApplicationMutationSource>,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::Input: Clone + Send + Sync,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::IdempotencyKey:
            WorthQueryAutoIdempotencyKey,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                Schema,
                <Intent::Binding as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
            >,
    {
        self.compute().dry_run(intent)
    }

    pub(in crate::session) fn advance_auto_intent<Intent>(
        &self,
        intent: Intent,
        mode: AutoMutationMode,
    ) -> AutoMutationResult<Schema, Intent::Binding>
    where
        Intent: ApplicationMutationIntent<Schema> + Clone + Send + Sync,
        Intent::Binding:
            ApplicationMutationBinding<Schema, SourceExpectation = NoApplicationMutationSource>,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::Input: Clone + Send + Sync,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::IdempotencyKey:
            WorthQueryAutoIdempotencyKey,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                Schema,
                <Intent::Binding as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
            >,
    {
        let scope = self.fresh_scope();
        let lease = self.open_lease(&scope).map_err(|cause| {
            WorthQuerySessionRunDenial::Request(
                WorthQueryApplicationRequestMutationDenial::ExecutionRequest(cause),
            )
        })?;
        let allocation = ExecutionAllocationPolicy::Execution(&lease);
        let graph = self.home.graph_runtime();
        graph
            .with_funded_application_completion(&scope, allocation, |phase| {
                let seed =
                    durable_branch_seed_in_advancement(graph, self.settings.branch, &phase).map_err(
                        |cause| {
                            WorthQuerySessionRunDenial::Request(
                                WorthQueryApplicationRequestMutationDenial::ProductSelection(cause),
                            )
                        },
                    )?;
                let principal = self.call_principal();
                let request = self.request_as(&principal, &scope);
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
                        .prepare_in_program_report_in_advancement(
                            &phase,
                            self.home.runtime(),
                            allocation,
                        )
                        .into_outcome()
                        .map_err(WorthQuerySessionRunDenial::Request)?;
                    match prepared {
                        WorthQueryApplicationProgramMutationPreparation::Settled(outcome)
                            if is_pre_submission_occupied(&outcome) =>
                        {
                            continue;
                        }
                        WorthQueryApplicationProgramMutationPreparation::Settled(outcome) => {
                            return Ok(WorthQueryApplicationRetainedMutationOutcome::Other(outcome));
                        }
                        WorthQueryApplicationProgramMutationPreparation::Prepared(candidate) => {
                            use WorthQueryApplicationRetainedMutationOutcome as Retained;
                            let committed = match mode {
                                AutoMutationMode::Publish => Retained::Other(
                                    candidate.commit_report_in_advancement(&phase, allocation).into_outcome(),
                                ),
                                AutoMutationMode::DryRun => Retained::Other(
                                    candidate.dry_run_in_advancement(&phase, allocation),
                                ),
                                AutoMutationMode::Pin => {
                                    candidate.commit_retaining_in_advancement(&phase, allocation)
                                }
                            };
                            match &committed {
                                Retained::Other(WorthQueryApplicationMutationOutcome::IdempotencyIntentDrift) => continue,
                                Retained::Other(outcome) => self.settle_mutation(&phase, outcome),
                                Retained::Committed {receipt, ..} => self.settle_commit(&phase, receipt),
                            }
                            return Ok(committed);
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
    }
}
