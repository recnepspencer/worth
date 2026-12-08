//! Caller-keyed one-shot execution through the installed program.
use super::{
    map_mutation_outcome, ApplicationMutationBinding, ApplicationMutationIntent,
    ApplicationMutationScopeResolution, ApplicationProgramDefinition, ApplicationSchema,
    BranchedMutationBinding, ExecutionAllocationPolicy, NoApplicationMutationSource,
    WorthQueryApplicationRequestMutationDenial, WorthQueryHostSession, WorthQuerySessionCommit,
    WorthQuerySessionRunDenial,
};
use worth_query_execution::facade::{
    primary_graph::{WorthQueryApplicationCommitDenialKind, WorthQueryApplicationUncommitted},
    product::WorthQueryExpectedHead,
};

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
        self.run_keyed(intent, idempotency_key, None)
    }

    /// Runs a caller-keyed mutation only if a fresh commit can start at `expected`.
    ///
    /// Obtain a head token from a serving-head snapshot or the undo cursor.
    /// A Directory token can also be parsed from an opaque string.
    /// The token names one branch occurrence and reference generation. A
    /// fresh key at a different head returns [`WorthQuerySessionRunDenial::HeadMoved`]
    /// without consuming the key.
    ///
    /// A committed key resolves first using the same canonical intent as
    /// [`Self::run_with_key`]. A matching retry returns the original receipt,
    /// regardless of the head supplied, including after reopening a Directory
    /// Home. A changed intent returns [`WorthQuerySessionRunDenial::IdempotencyIntentDrift`].
    pub fn run_with_key_at_head<Intent>(
        &self,
        intent: Intent,
        idempotency_key: &<Intent::Binding as ApplicationMutationBinding<Schema>>::IdempotencyKey,
        expected: impl Into<WorthQueryExpectedHead>,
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
        self.run_keyed(intent, idempotency_key, Some(&expected.into()))
    }

    fn run_keyed<Intent>(
        &self,
        intent: Intent,
        idempotency_key: &<Intent::Binding as ApplicationMutationBinding<Schema>>::IdempotencyKey,
        expected: Option<&WorthQueryExpectedHead>,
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
                    .execute_in_program_with_expected_head(
                        session.home.runtime(),
                        ExecutionAllocationPolicy::Execution(&lease),
                        expected,
                        |phase, receipt| session.settle_commit(phase, receipt),
                    )
                    .into_outcome()
                    .map_err(WorthQuerySessionRunDenial::from)?;
                let result = session.settle_keyed_blob_receipt(map_mutation_outcome(outcome));
                if expected.is_some() {
                    result.map_err(map_expected_head_denial)
                } else {
                    result
                }
            },
        )
    }
}

/// Fold equivalent no-effect results from preparation and the writer into
/// the caller-keyed API's typed refusal.
fn map_expected_head_denial<D>(
    denial: WorthQuerySessionRunDenial<D>,
) -> WorthQuerySessionRunDenial<D> {
    use WorthQueryApplicationCommitDenialKind as Kind;
    use WorthQueryApplicationUncommitted as Uncommitted;
    use WorthQuerySessionRunDenial as Run;
    let Run::Uncommitted(cause) = denial else {
        return denial;
    };
    match cause.as_ref() {
        Uncommitted::ProductStale(_) => Run::HeadMoved,
        Uncommitted::Denied(denial) => match denial.kind() {
            Kind::ExpectedHeadMoved => Run::HeadMoved,
            Kind::IdempotencyIntentDrift => Run::IdempotencyIntentDrift,
            _ => Run::Uncommitted(cause),
        },
        _ => Run::Uncommitted(cause),
    }
}
