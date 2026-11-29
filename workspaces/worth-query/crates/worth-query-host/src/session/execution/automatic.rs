//! One metered preparation loop for automatic-key publication and dry-run.
use super::*;

enum AutoMutationMode {
    Publish,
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
        map_mutation_outcome(self.advance_auto_intent(intent, AutoMutationMode::Publish)?)
    }

    /// Run a sourceless intent through Query and Native preparation and discard
    /// the candidate before World opens a publication.
    pub fn dry_run<Intent>(
        &self,
        intent: Intent,
    ) -> Result<
        crate::session::WorthQueryDryRunReceipt,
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
        use worth_query_execution::facade::primary_graph::WorthQueryApplicationUncommitted;
        match self.advance_auto_intent(intent, AutoMutationMode::DryRun)? {
            WorthQueryApplicationMutationOutcome::Commit(
                WorthQueryApplicationUncommitted::NoEffect(evidence),
            ) => evidence.into_dry_run().map_err(|evidence| {
                WorthQuerySessionRunDenial::Uncommitted(WorthQueryApplicationUncommitted::NoEffect(
                    evidence,
                ))
            }),
            outcome => match map_mutation_outcome(outcome) {
                Err(denial) => Err(denial),
                Ok(committed) => Err(WorthQuerySessionRunDenial::AlreadyCommitted(
                    committed.receipt,
                )),
            },
        }
    }

    fn advance_auto_intent<Intent>(
        &self,
        intent: Intent,
        mode: AutoMutationMode,
    ) -> Result<
        WorthQueryApplicationMutationOutcome<
            <Intent::Binding as ApplicationMutationBinding<Schema>>::Denial,
            <Intent::Binding as ApplicationMutationBinding<Schema>>::Result,
        >,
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
        let scope = self.fresh_scope();
        let lease = self.open_lease(&scope).map_err(|cause| {
            WorthQuerySessionRunDenial::Request(
                WorthQueryApplicationRequestMutationDenial::ExecutionRequest(cause),
            )
        })?;
        let allocation = ExecutionAllocationPolicy::Execution(&lease);
        let graph = self.home.primary_graph();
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
                            return Ok(outcome);
                        }
                        WorthQueryApplicationProgramMutationPreparation::Prepared(candidate) => {
                            let committed = match mode {
                                AutoMutationMode::Publish => candidate.commit_report_in_advancement(&phase, allocation).into_outcome(),
                                AutoMutationMode::DryRun => candidate.dry_run_in_advancement(&phase, allocation),
                            };
                            if matches!(
                                committed,
                                WorthQueryApplicationMutationOutcome::IdempotencyIntentDrift
                            ) {
                                continue;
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
