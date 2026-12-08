//! One metered preparation loop for automatic-key publication and dry-run.
use super::*;
use worth_query_execution::facade::primary_graph::{
    WorthQueryApplicationCommitDenialKind as CommitDenial,
    WorthQueryApplicationUncommitted as Uncommitted,
    WorthQueryOperationAuthorizationDenialKind as Authorization,
    WorthQueryOperationAuthorizationRefusalKind as Refusal,
    WorthQueryProductBranchAdmissionRefusalKind as BasisRefusal,
};

// Re-admissions share the original deadline, cancellation and work ceiling.
const MAX_BASIS_RETRIES: usize = 8;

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
    /// auto idempotency key derived from canonical durable branch state and
    /// the invocation's probe range. One request funds preparation and retries.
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
            BranchedMutationBinding<Schema, SourceExpectation = NoApplicationMutationSource>,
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
            BranchedMutationBinding<Schema, SourceExpectation = NoApplicationMutationSource>,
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
            BranchedMutationBinding<Schema, SourceExpectation = NoApplicationMutationSource>,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::Input: Clone + Send + Sync,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::IdempotencyKey:
            WorthQueryAutoIdempotencyKey,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                Schema,
                <Intent::Binding as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
            >,
    {
        let mut blob_hold = if matches!(mode, AutoMutationMode::Pin) {
            self.home
                .global()
                .and_then(|global| global.blob_snapshot_hold())
        } else {
            None
        };
        let scope = self.fresh_scope();
        let keys = self
            .home
            .auto_key_claims()
            .claim()
            .ok_or(WorthQuerySessionRunDenial::AutoIdempotencyKeysExhausted)?;
        let lease = self.open_lease(&scope).map_err(|cause| {
            WorthQuerySessionRunDenial::from(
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
                            WorthQuerySessionRunDenial::from(
                                WorthQueryApplicationRequestMutationDenial::ProductSelection(cause),
                            )
                        },
                    )?;
                let principal = self.call_principal();
                let request = self.request_as(&principal, &scope);
                let mut basis_retries = MAX_BASIS_RETRIES;
                'probe: for probe in keys.probes() {
                    let key =
                        <Intent::Binding as ApplicationMutationBinding<Schema>>::IdempotencyKey::derive_auto_key(
                            seed, probe,
                        );
                    loop {
                        use WorthQueryApplicationProgramMutationPreparation as Preparation;
                        use WorthQueryApplicationRetainedMutationOutcome as Retained;
                        let prepared = request
                            .advanced()
                            .mutate(intent.clone())
                            .without_source()
                            .idempotency(&key)
                            .prepare_in_warm_session(
                                &phase,
                                self.home.runtime(),
                                allocation,
                                &self.settings.admission_cache,
                            )
                            .into_outcome();
                        let candidate = match prepared {
                            Ok(Preparation::Settled(outcome)) if is_pre_submission_occupied(&outcome) => {
                                continue 'probe;
                            }
                            Ok(Preparation::Settled(outcome)) => return Ok(Retained::Other(outcome)),
                            Ok(Preparation::Prepared(candidate)) => candidate,
                            Err(cause) if basis_retries > 0 && preparation_basis_stale(&cause) => {
                                basis_retries -= 1;
                                continue;
                            }
                            Err(cause) => return Err(WorthQuerySessionRunDenial::from(cause)),
                        };
                        let mut committed = match mode {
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
                            Retained::Other(outcome) if is_auto_key_drift(outcome) => {
                                continue 'probe;
                            }
                            Retained::Other(WorthQueryApplicationMutationOutcome::Commit(outcome))
                                if basis_retries > 0 && commit_basis_stale(outcome) =>
                            {
                                basis_retries -= 1;
                                continue;
                            }
                            Retained::Other(outcome) => self.settle_mutation(&phase, outcome),
                            Retained::Committed {receipt, ..} => self.settle_commit(&phase, receipt),
                        }
                        if let Retained::Committed { retained, .. } = &mut committed {
                            retained.bind_blob_snapshot_hold(blob_hold.take());
                        }
                        return Ok(committed);
                    }
                }
                Err(WorthQuerySessionRunDenial::AutoIdempotencyKeysExhausted)
            })
            .map_err(|cause| {
                WorthQuerySessionRunDenial::from(
                    WorthQueryApplicationRequestMutationDenial::ExecutionRequest(cause),
                )
            })?
    }
}

fn preparation_basis_stale(cause: &WorthQueryApplicationRequestMutationDenial) -> bool {
    use worth_query_execution::facade::primary_graph::WorthQueryProductBranchAdmissionDenial;
    use WorthQueryApplicationRequestMutationDenial as Denial;

    match cause {
        Denial::Authorization(cause) => authorization_basis_stale(cause.kind()),
        Denial::Idempotency(cause) => cause
            .authorization()
            .is_some_and(|cause| authorization_basis_stale(cause.kind())),
        Denial::ProductSelection(WorthQueryProductBranchAdmissionDenial::Refused(
            BasisRefusal::ObservationStaleSourceHead,
        )) => true,
        _ => false,
    }
}

fn commit_basis_stale(outcome: &Uncommitted) -> bool {
    match outcome {
        Uncommitted::ProductStale(_) | Uncommitted::Stale(_) => true,
        Uncommitted::Denied(cause) => {
            cause.kind() == CommitDenial::ProductBasisStale
                || cause
                    .authorization_denial_kind()
                    .is_some_and(authorization_basis_stale)
        }
        _ => false,
    }
}

fn authorization_basis_stale(kind: Authorization) -> bool {
    matches!(
        kind,
        Authorization::Refused(
            Refusal::StaleAuthorization
                | Refusal::ProductSecurityBasis(BasisRefusal::ObservationStaleSourceHead)
        )
    )
}
