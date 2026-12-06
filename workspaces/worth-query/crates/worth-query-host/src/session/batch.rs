//! Authoring and resolution of atomic edit envelopes under a Session request.

use worth_query_declaration::facade::{
    application_operation::{
        ApplicationMutationBinding, ApplicationMutationIntent, ApplicationMutationScopeResolution,
        NoApplicationMutationSource,
    },
    application_program::ApplicationProgramDefinition,
    application_schema::ApplicationSchema,
};
use worth_query_execution::facade::primary_graph::WorthQueryAdmittedIdempotencyRead;
use worth_query_execution::facade::product::WorthQueryExpectedHead;
use worth_query_publication::facade::application_entry::{
    NoEditStages, WorthQueryApplicationRecoveryRequestDenial, WorthQueryEditEnvelope,
    WorthQueryEditEnvelopeExecutionDenial, WorthQueryEditEnvelopeOutcome,
    WorthQueryRuntimeEditEnvelope,
};

use super::WorthQueryHostSession;
use crate::application_home::branch_catalog::HomeUndoStepLabel;

use super::UndoDenial;

pub struct SessionBatch<'call, 'home, Schema: ApplicationSchema, Program> {
    session: &'call WorthQueryHostSession<'home, Schema, Program>,
    label: Option<HomeUndoStepLabel>,
    ordered: bool,
    expected_head: Option<WorthQueryExpectedHead>,
}

impl<'home, Schema: ApplicationSchema, Program> WorthQueryHostSession<'home, Schema, Program> {
    pub fn batch(&self) -> SessionBatch<'_, 'home, Schema, Program> {
        SessionBatch {
            session: self,
            label: None,
            ordered: false,
            expected_head: None,
        }
    }
}

impl<Schema: ApplicationSchema, Program> SessionBatch<'_, '_, Schema, Program> {
    /// Executes runtime stages in authoring order, with each stage reading
    /// the preceding stages' writes. The key names that order as intent.
    /// A refused stage discards the entire batch before publication. The
    /// ordinary effect conflict rules still apply to overlapping writes.
    pub fn ordered(mut self) -> Self {
        self.ordered = true;
        self
    }

    /// Requires a fresh batch to start at this branch head.
    ///
    /// Take the token from a serving-head snapshot, undo cursor, or commit
    /// receipt. A Directory token can also be parsed from an opaque string. A
    /// stale head yields an uncommitted `ExpectedHeadMoved` denial and leaves
    /// the caller key unused. The same key and intent recover the original
    /// receipt first, including after reopening a Directory Home.
    pub fn at_head(mut self, expected: impl Into<WorthQueryExpectedHead>) -> Self {
        self.expected_head = Some(expected.into());
        self
    }

    /// Names the undo step if this batch writes a new commit.
    pub fn label(mut self, label: impl Into<String>) -> Result<Self, UndoDenial> {
        self.label =
            Some(HomeUndoStepLabel::new(label.into()).map_err(|_| UndoDenial::InvalidLabel)?);
        Ok(self)
    }
}

type BatchOutcome<E> =
    Result<Result<WorthQueryEditEnvelopeOutcome, E>, WorthQueryEditEnvelopeExecutionDenial>;

impl<Schema, Program> SessionBatch<'_, '_, Schema, Program>
where
    Schema: ApplicationSchema,
    Program: ApplicationProgramDefinition<Schema>,
{
    /// Inspect installed handler support. Actual candidate admission checks the
    /// selected branch, current principal, and every stage's own preconditions.
    pub fn supports_candidate_planning<Binding: ApplicationMutationBinding<Schema>>(&self) -> bool {
        self.session
            .home
            .graph_runtime()
            .supports_candidate_planning::<Binding>()
    }

    /// Author a runtime-length envelope. The default uses declared
    /// dependencies to schedule stages and refuses cycles. The inner result
    /// carries an author's refusal and no draft is submitted on that path.
    pub fn run<Key, E>(
        self,
        key: Key,
        author: impl FnOnce(
            &mut WorthQueryRuntimeEditEnvelope<'_, '_, Schema, Program, Key>,
        ) -> Result<(), E>,
    ) -> BatchOutcome<E>
    where
        Key: serde::Serialize + Send + Sync + 'static,
    {
        let runtime = self.session.home.runtime();
        let ordered = self.ordered;
        let expected = self.expected_head;
        self.execute(|draft, phase| {
            let mut stages = if ordered {
                draft.ordered().idempotency(key).runtime_stages(runtime)
            } else {
                draft.idempotency(key).runtime_stages(runtime)
            };
            match author(&mut stages) {
                Ok(()) => stages
                    .at_expected_head(expected)
                    .execute_performed_in_advancement(phase)
                    .map(Ok),
                Err(refusal) => Ok(Err(refusal)),
            }
        })
    }

    fn execute<E>(
        self,
        execute: impl FnOnce(
            WorthQueryEditEnvelope<'_, Schema, NoEditStages>,
            &super::WorthQueryAdvancementPhase<'_>,
        ) -> BatchOutcome<E>,
    ) -> BatchOutcome<E> {
        self.session.observe_write(
            crate::application_home::diagnostics::TransactionKind::Batch,
            "edit_envelope",
            crate::session::write_refusal::batch,
            |session| {
                let scope = session.fresh_scope();
                let principal = session.call_principal();
                let request = session.request_as(&principal, &scope);
                session
                    .with_commit_phase(&scope, |phase| {
                        let outcome = execute(request.edit_envelope(), phase)?;
                        if let Ok(WorthQueryEditEnvelopeOutcome::Committed(committed)) = &outcome {
                            session.settle_commit_with_label(
                                phase,
                                committed.receipt(),
                                self.label,
                            );
                        }
                        Ok(outcome)
                    })
                    .map_err(Self::execution_denial)?
            },
        )
    }

    fn execution_denial(
        cause: super::WorthQueryAdvancementDenial,
    ) -> WorthQueryEditEnvelopeExecutionDenial {
        WorthQueryEditEnvelopeExecutionDenial::from_advancement(Program::IDENTITY.as_str(), cause)
    }

    /// Inspect a sourceless keyed action without running its handler.
    /// Workflow-owned actions require their original workflow recovery owner.
    pub fn resolve_idempotency<Intent>(
        &self,
        intent: Intent,
        key: &<Intent::Binding as ApplicationMutationBinding<Schema>>::IdempotencyKey,
    ) -> Result<WorthQueryAdmittedIdempotencyRead, WorthQueryApplicationRecoveryRequestDenial>
    where
        Intent: ApplicationMutationIntent<Schema>,
        Intent::Binding:
            ApplicationMutationBinding<Schema, SourceExpectation = NoApplicationMutationSource>,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::Input: Clone + Send + Sync,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                Schema,
                <Intent::Binding as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
            >,
    {
        let session = self.session;
        let scope = session.fresh_scope();
        let principal = session.call_principal();
        let request = session.request_as(&principal, &scope);
        session
            .with_funded_advancement(&scope, |phase| {
                request
                    .advanced()
                    .mutate(intent)
                    .without_source()
                    .idempotency(key)
                    .resolve_idempotency(&phase, session.home.runtime())
            })
            .map_err(|cause| {
                WorthQueryApplicationRecoveryRequestDenial::from(
                    super::WorthQueryApplicationRequestMutationDenial::ExecutionRequest(cause),
                )
            })?
    }
}
