//! Authoring and resolution of atomic edit envelopes under a Session request.

use std::convert::Infallible;

use worth_execution::ExecutionAllocationPolicy;
use worth_query_declaration::facade::{
    application_operation::{
        ApplicationMutationBinding, ApplicationMutationIntent, ApplicationMutationScopeResolution,
        NoApplicationMutationSource,
    },
    application_program::ApplicationProgramDefinition,
    application_schema::ApplicationSchema,
};
use worth_query_execution::facade::primary_graph::WorthQueryAdmittedIdempotencyRead;
use worth_query_publication::facade::application_entry::{
    CaptureEditStages, NoEditStages, WorthQueryApplicationRecoveryRequestDenial,
    WorthQueryEditEnvelope, WorthQueryEditEnvelopeExecutionDenial, WorthQueryEditEnvelopeOutcome,
    WorthQueryKeyedEditEnvelope, WorthQueryRuntimeEditEnvelope,
};

use super::WorthQueryHostSession;
use crate::application_home::branch_catalog::{record_step_label_in_phase, HomeUndoStepLabel};

pub struct SessionBatch<'call, 'home, Schema: ApplicationSchema, Program> {
    session: &'call WorthQueryHostSession<'home, Schema, Program>,
    label: Option<HomeUndoStepLabel>,
}

impl<'home, Schema: ApplicationSchema, Program> WorthQueryHostSession<'home, Schema, Program> {
    pub fn batch(&self) -> SessionBatch<'_, 'home, Schema, Program> {
        SessionBatch::new(self, None)
    }
}

impl<'call, 'home, Schema: ApplicationSchema, Program> SessionBatch<'call, 'home, Schema, Program> {
    pub(super) fn new(
        session: &'call WorthQueryHostSession<'home, Schema, Program>,
        label: Option<HomeUndoStepLabel>,
    ) -> Self {
        Self { session, label }
    }
}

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

    /// Author and execute a typed edit envelope on one selected program.
    pub fn edit_envelope<Stages, Key>(
        &self,
        author: impl for<'request> FnOnce(
            WorthQueryEditEnvelope<'request, Schema, NoEditStages>,
        )
            -> WorthQueryKeyedEditEnvelope<'request, Schema, Stages, Key>,
    ) -> Result<WorthQueryEditEnvelopeOutcome, WorthQueryEditEnvelopeExecutionDenial>
    where
        Stages: CaptureEditStages<Schema, Program, Key>,
        Key: serde::Serialize + Send + Sync + 'static,
    {
        self.try_edit_envelope::<_, _, Infallible>(|draft| Ok(author(draft)))
            .map(|outcome| outcome.unwrap_or_else(|never| match never {}))
    }

    /// Author a typed envelope, discarding the draft if the author returns an error.
    /// The inner result carries the author's error.
    pub fn try_edit_envelope<Stages, Key, E>(
        &self,
        author: impl for<'request> FnOnce(
            WorthQueryEditEnvelope<'request, Schema, NoEditStages>,
        ) -> Result<
            WorthQueryKeyedEditEnvelope<'request, Schema, Stages, Key>,
            E,
        >,
    ) -> Result<Result<WorthQueryEditEnvelopeOutcome, E>, WorthQueryEditEnvelopeExecutionDenial>
    where
        Stages: CaptureEditStages<Schema, Program, Key>,
        Key: serde::Serialize + Send + Sync + 'static,
    {
        self.execute(|draft, phase| {
            let envelope = match author(draft) {
                Ok(envelope) => envelope,
                Err(refusal) => return Ok(Err(refusal)),
            };
            envelope
                .execute_performed_in_advancement(self.session.home.runtime(), phase)
                .map(Ok)
        })
    }

    /// Author a runtime-length envelope on the same atomic publication path.
    /// Declared dependencies order its stages; a cycle of them refuses.
    pub fn runtime_stages<Key>(
        &self,
        key: Key,
        author: impl FnOnce(&mut WorthQueryRuntimeEditEnvelope<'_, '_, Schema, Program, Key>),
    ) -> Result<WorthQueryEditEnvelopeOutcome, WorthQueryEditEnvelopeExecutionDenial>
    where
        Key: serde::Serialize + Send + Sync + 'static,
    {
        self.try_runtime_stages::<_, Infallible>(key, |stages| {
            author(stages);
            Ok(())
        })
        .map(|outcome| outcome.unwrap_or_else(|never| match never {}))
    }

    /// Author dependency-ordered stages, discarding the draft if the author returns an error.
    /// The inner result carries the author's error.
    pub fn try_runtime_stages<Key, E>(
        &self,
        key: Key,
        author: impl FnOnce(
            &mut WorthQueryRuntimeEditEnvelope<'_, '_, Schema, Program, Key>,
        ) -> Result<(), E>,
    ) -> Result<Result<WorthQueryEditEnvelopeOutcome, E>, WorthQueryEditEnvelopeExecutionDenial>
    where
        Key: serde::Serialize + Send + Sync + 'static,
    {
        self.execute_runtime_stages(key, |draft| draft, author)
    }

    /// Author a runtime-length envelope whose stages run in the authored order,
    /// each reading what the stages before it produced. The order is part of
    /// the intent `key` names.
    pub fn ordered_runtime_stages<Key>(
        &self,
        key: Key,
        author: impl FnOnce(&mut WorthQueryRuntimeEditEnvelope<'_, '_, Schema, Program, Key>),
    ) -> Result<WorthQueryEditEnvelopeOutcome, WorthQueryEditEnvelopeExecutionDenial>
    where
        Key: serde::Serialize + Send + Sync + 'static,
    {
        self.try_ordered_runtime_stages::<_, Infallible>(key, |stages| {
            author(stages);
            Ok(())
        })
        .map(|outcome| outcome.unwrap_or_else(|never| match never {}))
    }

    /// Author stages in the given order, discarding the draft if the author returns an error.
    /// The inner result carries the author's error.
    pub fn try_ordered_runtime_stages<Key, E>(
        &self,
        key: Key,
        author: impl FnOnce(
            &mut WorthQueryRuntimeEditEnvelope<'_, '_, Schema, Program, Key>,
        ) -> Result<(), E>,
    ) -> Result<Result<WorthQueryEditEnvelopeOutcome, E>, WorthQueryEditEnvelopeExecutionDenial>
    where
        Key: serde::Serialize + Send + Sync + 'static,
    {
        self.execute_runtime_stages(key, |draft| draft.ordered(), author)
    }

    fn execute_runtime_stages<Key, Order, E>(
        &self,
        key: Key,
        order: impl for<'request> FnOnce(
            WorthQueryEditEnvelope<'request, Schema, NoEditStages>,
        ) -> WorthQueryEditEnvelope<
            'request,
            Schema,
            NoEditStages<Order>,
        >,
        author: impl FnOnce(
            &mut WorthQueryRuntimeEditEnvelope<'_, '_, Schema, Program, Key>,
        ) -> Result<(), E>,
    ) -> Result<Result<WorthQueryEditEnvelopeOutcome, E>, WorthQueryEditEnvelopeExecutionDenial>
    where
        Key: serde::Serialize + Send + Sync + 'static,
    {
        self.execute(|draft, phase| {
            let mut stages = order(draft)
                .idempotency(key)
                .runtime_stages(self.session.home.runtime());
            if let Err(refusal) = author(&mut stages) {
                return Ok(Err(refusal));
            }
            stages.execute_performed_in_advancement(phase).map(Ok)
        })
    }

    fn execute<E>(
        &self,
        execute: impl FnOnce(
            WorthQueryEditEnvelope<'_, Schema, NoEditStages>,
            &super::WorthQueryAdvancementPhase<'_>,
        ) -> Result<
            Result<WorthQueryEditEnvelopeOutcome, E>,
            WorthQueryEditEnvelopeExecutionDenial,
        >,
    ) -> Result<Result<WorthQueryEditEnvelopeOutcome, E>, WorthQueryEditEnvelopeExecutionDenial>
    {
        self.session.tapped_batch(|session| {
            let scope = session.fresh_scope();
            let principal = session.call_principal();
            let request = session.request_as(&principal, &scope);
            let lease = session.open_lease(&scope).map_err(Self::execution_denial)?;
            session
                .home
                .graph_runtime()
                .with_funded_application_completion(
                    &scope,
                    ExecutionAllocationPolicy::Execution(&lease),
                    |phase| {
                        let outcome = execute(request.edit_envelope(), &phase)?;
                        if let (
                            Some(label),
                            Ok(WorthQueryEditEnvelopeOutcome::Committed(committed)),
                        ) = (&self.label, &outcome)
                        {
                            let commit = committed
                                .receipt()
                                .committed_product_publication()
                                .composite_commit();
                            record_step_label_in_phase(session, &phase, commit, label.clone());
                        }
                        Ok(outcome)
                    },
                )
                .map_err(Self::execution_denial)?
        })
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
