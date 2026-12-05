//! A creator mutation that enrolls its workflow instance, funded by the
//! Session's own lease, principal, branch and installed workflow vocabulary.
use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityRequest,
    application_operation::{
        ApplicationCapabilityMutationBinding, ApplicationMutationBinding,
        ApplicationMutationIntent, ApplicationMutationScopeBinding,
        ApplicationMutationScopeResolution, NoApplicationMutationSource,
        WorthQueryApplicationOutputRole, WorthQueryCreateOutput,
    },
    application_program::{ApplicationProgramDefinition, ApplicationWorkflowSpec},
    application_schema::ApplicationSchema,
};
use worth_query_execution::facade::primary_graph::WorthQueryApplicationAttemptDenial;
use worth_query_publication::facade::application_entry::{
    PublishedWorkflowDefinitionRef, PublishedWorkflowInstanceRef,
    WorthQueryApplicationRequestMutationDenial, WorthQueryWorkflowBirthBindingDenial,
    WorthQueryWorkflowInstancePreparationDenial,
};

use super::SessionWorkflows;
use crate::session::execution::map_mutation_outcome;
use crate::session::{
    WorthQueryOwnedSession, WorthQueryOwnedSessionDenial, WorthQuerySessionCommit,
    WorthQuerySessionRunDenial,
};

type Binding<Schema, Intent> = <Intent as ApplicationMutationIntent<Schema>>::Binding;
type BirthResult<Schema, Intent> =
    <Binding<Schema, Intent> as ApplicationMutationBinding<Schema>>::Result;
type BirthDomainDenial<Schema, Intent> =
    <Binding<Schema, Intent> as ApplicationMutationBinding<Schema>>::Denial;

/// The committed creator mutation and the workflow instance it enrolled.
#[derive(Debug)]
#[must_use = "the enrolled instance is the handle for the workflow's next step"]
pub struct WorthQuerySessionWorkflowBirth<R> {
    instance: PublishedWorkflowInstanceRef,
    commit: WorthQuerySessionCommit<R>,
}

impl<R> WorthQuerySessionWorkflowBirth<R> {
    pub const fn instance(&self) -> &PublishedWorkflowInstanceRef {
        &self.instance
    }

    pub const fn commit(&self) -> &WorthQuerySessionCommit<R> {
        &self.commit
    }

    pub fn into_parts(self) -> (PublishedWorkflowInstanceRef, WorthQuerySessionCommit<R>) {
        (self.instance, self.commit)
    }
}

/// Why a Session could not enroll a workflow birth. Nothing is written
/// unless the creator mutation itself commits.
#[derive(Debug)]
pub enum WorthQuerySessionWorkflowBirthDenial<DomainDenial> {
    /// The Home has not retained the workflow spec this birth enrolls.
    WorkflowNotRetained,
    Preparation(WorthQueryWorkflowInstancePreparationDenial),
    Binding(WorthQueryWorkflowBirthBindingDenial),
    Run(WorthQuerySessionRunDenial<DomainDenial>),
    /// The creator committed, but its receipt names no enrolled instance.
    Instance(WorthQueryApplicationAttemptDenial),
}

impl<Schema, Program> SessionWorkflows<'_, '_, Schema, Program>
where
    Schema: ApplicationSchema + 'static,
    Program: ApplicationProgramDefinition<Schema>,
{
    /// Authorize the creator input against the current definition, then run it
    /// under the Session's lease so its commit enrolls exactly one instance of
    /// `Spec` whose `Role` output is the created subject.
    pub fn enroll_birth<Spec, Role, Intent>(
        &self,
        definition: PublishedWorkflowDefinitionRef,
        intent: Intent,
        idempotency_key: &<Binding<Schema, Intent> as ApplicationMutationBinding<Schema>>::IdempotencyKey,
    ) -> Result<
        WorthQuerySessionWorkflowBirth<BirthResult<Schema, Intent>>,
        WorthQuerySessionWorkflowBirthDenial<BirthDomainDenial<Schema, Intent>>,
    >
    where
        Spec: ApplicationWorkflowSpec<Schema = Schema>,
        Role: WorthQueryApplicationOutputRole<
            Schema = Schema,
            Contract = <Binding<Schema, Intent> as ApplicationMutationBinding<Schema>>::Output,
            Action = WorthQueryCreateOutput,
        >,
        Intent: ApplicationMutationIntent<Schema> + Clone + Send + Sync,
        Binding<Schema, Intent>: ApplicationCapabilityMutationBinding<
            Schema,
            SourceExpectation = NoApplicationMutationSource,
        >,
        <Binding<Schema, Intent> as ApplicationMutationBinding<Schema>>::Input: Clone
            + Send
            + Sync
            + ApplicationCapabilityRequest<
                Schema,
                <Binding<Schema, Intent> as ApplicationCapabilityMutationBinding<Schema>>::Capability,
                Scope = <<Binding<Schema, Intent> as ApplicationMutationBinding<Schema>>::ScopeBinding
                    as ApplicationMutationScopeBinding<Schema>>::Scope,
            >,
        <Binding<Schema, Intent> as ApplicationMutationBinding<Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                Schema,
                <Binding<Schema, Intent> as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
            >,
{
        use WorthQuerySessionWorkflowBirthDenial as Denial;
        self.session.observe_mutation::<Binding<Schema, Intent>, _>(
            crate::application_home::diagnostics::TransactionKind::Workflow,
            crate::session::write_refusal::birth,
            |session| {
                let vocabulary = || self.vocabulary::<Spec>().ok_or(Denial::WorkflowNotRetained);
                let scope = session.fresh_scope();
                let principal = session.call_principal();
                // Preparation opens its own unfunded advancement; only the creator's
                // execution below consumes the Session's lease.
                let required = session
                    .request_as(&principal, &scope)
                    .advanced()
                    .mutate(intent.clone())
                    .without_source()
                    .idempotency(idempotency_key)
                    .prepare_workflow_birth::<Spec, Role>(vocabulary()?, definition)
                    .map_err(Denial::Preparation)?;
                let bound = session
                    .request_as(&principal, &scope)
                    .advanced()
                    .mutate(intent)
                    .without_source()
                    .idempotency(idempotency_key)
                    .for_workflow_birth::<Spec, Role>(vocabulary()?, &required)
                    .map_err(Denial::Binding)?;
                let lease = session.open_lease(&scope).map_err(|cause| {
                    Denial::Run(WorthQuerySessionRunDenial::Request(
                        WorthQueryApplicationRequestMutationDenial::ExecutionRequest(cause),
                    ))
                })?;
                let outcome = bound
                    .execute_capability_in_program_with_settlement(
                        session.home.runtime(),
                        worth_execution::ExecutionAllocationPolicy::Execution(&lease),
                        |phase, receipt| session.settle_commit(phase, receipt),
                    )
                    .map_err(|cause| Denial::Run(WorthQuerySessionRunDenial::Request(cause)))?;
                let commit = map_mutation_outcome(outcome).map_err(Denial::Run)?;
                let instance = required
                    .instance_in(commit.receipt())
                    .map_err(Denial::Instance)?;
                Ok(WorthQuerySessionWorkflowBirth { instance, commit })
            },
        )
    }
}

impl<Schema, Program> WorthQueryOwnedSession<Schema, Program>
where
    Schema: ApplicationSchema + 'static,
    Program: ApplicationProgramDefinition<Schema> + 'static,
{
    /// [`SessionWorkflows::enroll_birth`] on the owned Session; refuses
    /// `HomeClosed` once its Home closed.
    #[allow(clippy::type_complexity)]
    pub fn enroll_workflow_birth<Spec, Role, Intent>(
        &self,
        definition: PublishedWorkflowDefinitionRef,
        intent: Intent,
        idempotency_key: &<Binding<Schema, Intent> as ApplicationMutationBinding<Schema>>::IdempotencyKey,
    ) -> Result<
        WorthQuerySessionWorkflowBirth<BirthResult<Schema, Intent>>,
        WorthQueryOwnedSessionDenial<
            WorthQuerySessionWorkflowBirthDenial<BirthDomainDenial<Schema, Intent>>,
        >,
    >
    where
        Spec: ApplicationWorkflowSpec<Schema = Schema>,
        Role: WorthQueryApplicationOutputRole<
            Schema = Schema,
            Contract = <Binding<Schema, Intent> as ApplicationMutationBinding<Schema>>::Output,
            Action = WorthQueryCreateOutput,
        >,
        Intent: ApplicationMutationIntent<Schema> + Clone + Send + Sync,
        Binding<Schema, Intent>: ApplicationCapabilityMutationBinding<
            Schema,
            SourceExpectation = NoApplicationMutationSource,
        >,
        <Binding<Schema, Intent> as ApplicationMutationBinding<Schema>>::Input: Clone
            + Send
            + Sync
            + ApplicationCapabilityRequest<
                Schema,
                <Binding<Schema, Intent> as ApplicationCapabilityMutationBinding<Schema>>::Capability,
                Scope = <<Binding<Schema, Intent> as ApplicationMutationBinding<Schema>>::ScopeBinding
                    as ApplicationMutationScopeBinding<Schema>>::Scope,
            >,
        <Binding<Schema, Intent> as ApplicationMutationBinding<Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                Schema,
                <Binding<Schema, Intent> as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
            >,
{
        self.try_with_session(|session| {
            session.workflows().enroll_birth::<Spec, Role, Intent>(
                definition,
                intent,
                idempotency_key,
            )
        })
    }
}

worth_query_admission::query_denial_report!(
    impl [DomainDenial: worth_execution::report::Reportable + 'static]
    WorthQuerySessionWorkflowBirthDenial<DomainDenial>,
    "query.host.session.workflow_birth", "The Session could not enroll the workflow birth.",
    match {
        Self::WorkflowNotRetained => (code "query.host.session.workflow_not_retained", NotFound),
        Self::Preparation(cause) => (from cause),
        Self::Binding(cause) => (from cause),
        Self::Run(cause) => (from cause),
        Self::Instance(cause) => (from cause),
    }
);
