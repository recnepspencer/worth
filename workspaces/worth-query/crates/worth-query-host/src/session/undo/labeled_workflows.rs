//! Label successful workflow commits through the session's existing workflow entry points.
use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityRequest,
    application_operation::{
        ApplicationCapabilityMutationBinding, ApplicationConventionalAdmission,
        ApplicationMutationAdmissionBinding, ApplicationMutationBinding, ApplicationMutationIntent,
        ApplicationMutationScopeBinding, ApplicationMutationScopeResolution,
        NoApplicationMutationSource, WorthQueryApplicationOutputRole, WorthQueryCreateOutput,
    },
    application_program::ApplicationWorkflowSpec,
};
use worth_query_publication::facade::application_entry::{
    PublishedWorkflowDefinitionRef, RequiredWorkflowOperation,
};

use super::{LabeledSession, OwnedLabeledSession};
use crate::application_home::branch_catalog::record_step_label;
use crate::program::InstallableProgram;
use crate::session::{
    WorthQueryOwnedSessionDenial, WorthQuerySessionCommit, WorthQuerySessionWorkflowBirth,
    WorthQuerySessionWorkflowBirthDenial, WorthQuerySessionWorkflowOperationDenial,
};

type Binding<S, I> = <I as ApplicationMutationIntent<S>>::Binding;
type MutationResult<S, I> = <Binding<S, I> as ApplicationMutationBinding<S>>::Result;
type DomainDenial<S, I> = <Binding<S, I> as ApplicationMutationBinding<S>>::Denial;
type Birth<S, I> = WorthQuerySessionWorkflowBirth<MutationResult<S, I>>;
type BirthDenial<S, I> = WorthQuerySessionWorkflowBirthDenial<DomainDenial<S, I>>;
type OperationDenial<S, I> = WorthQuerySessionWorkflowOperationDenial<DomainDenial<S, I>>;

/// Workflow writes that label their successful commit as a workspace undo step.
pub struct LabeledSessionWorkflows<'call, 'home, P: InstallableProgram>(
    pub(super) LabeledSession<'call, 'home, P>,
);

/// [`LabeledSessionWorkflows`] for an owned session.
pub struct OwnedLabeledSessionWorkflows<'session, P: InstallableProgram>(
    pub(super) OwnedLabeledSession<'session, P>,
);

impl<P: InstallableProgram> LabeledSessionWorkflows<'_, '_, P>
where
    P::Schema: 'static,
{
    /// Enroll a workflow birth and label its creator commit.
    pub fn enroll_birth<Spec, Role, Intent>(
        self,
        definition: PublishedWorkflowDefinitionRef,
        intent: Intent,
        idempotency_key: &<Binding<P::Schema, Intent> as ApplicationMutationBinding<P::Schema>>::IdempotencyKey,
    ) -> Result<Birth<P::Schema, Intent>, BirthDenial<P::Schema, Intent>>
    where
        Spec: ApplicationWorkflowSpec<Schema = P::Schema>,
        Role: WorthQueryApplicationOutputRole<
            Schema = P::Schema,
            Contract = <Binding<P::Schema, Intent> as ApplicationMutationBinding<P::Schema>>::Output,
            Action = WorthQueryCreateOutput,
        >,
        Intent: ApplicationMutationIntent<P::Schema> + Clone + Send + Sync,
        Binding<P::Schema, Intent>: ApplicationCapabilityMutationBinding<
            P::Schema,
            SourceExpectation = NoApplicationMutationSource,
        >,
        <Binding<P::Schema, Intent> as ApplicationMutationBinding<P::Schema>>::Input: Clone
            + Send
            + Sync
            + ApplicationCapabilityRequest<
                P::Schema,
                <Binding<P::Schema, Intent> as ApplicationCapabilityMutationBinding<P::Schema>>::Capability,
                Scope = <<Binding<P::Schema, Intent> as ApplicationMutationBinding<P::Schema>>::ScopeBinding
                    as ApplicationMutationScopeBinding<P::Schema>>::Scope,
            >,
        <Binding<P::Schema, Intent> as ApplicationMutationBinding<P::Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                P::Schema,
                <Binding<P::Schema, Intent> as ApplicationMutationBinding<P::Schema>>::PrincipalIdentity,
            >,
{
        let labeled = self.0;
        let committed = labeled
            .session
            .workflows()
            .enroll_birth::<Spec, Role, Intent>(definition, intent, idempotency_key)?;
        let commit = committed
            .commit()
            .receipt()
            .committed_product_publication()
            .composite_commit();
        record_step_label(labeled.session, commit, labeled.label);
        Ok(committed)
    }

    /// Execute a conventionally admitted workflow operation and label its commit.
    pub fn execute_operation<Spec, I>(
        self,
        required: &RequiredWorkflowOperation,
        intent: I,
        key: &<Binding<P::Schema, I> as ApplicationMutationBinding<P::Schema>>::IdempotencyKey,
    ) -> Result<WorthQuerySessionCommit<MutationResult<P::Schema, I>>, OperationDenial<P::Schema, I>>
    where
        Spec: ApplicationWorkflowSpec<Schema = P::Schema>,
        I: ApplicationMutationIntent<P::Schema> + Clone + Send + Sync,
        Binding<P::Schema, I>: ApplicationMutationBinding<P::Schema, SourceExpectation = NoApplicationMutationSource>
            + ApplicationMutationAdmissionBinding<
                P::Schema,
                Admission = ApplicationConventionalAdmission,
            >,
        <Binding<P::Schema, I> as ApplicationMutationBinding<P::Schema>>::Input:
            Clone + Send + Sync,
        <Binding<P::Schema, I> as ApplicationMutationBinding<P::Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                P::Schema,
                <Binding<P::Schema, I> as ApplicationMutationBinding<P::Schema>>::PrincipalIdentity,
            >,
    {
        let labeled = self.0;
        let committed = labeled
            .session
            .workflows()
            .execute_operation::<Spec, I>(required, intent, key)?;
        Ok(labeled.record_commit(committed))
    }

    /// Execute a capability-bound workflow operation and label its commit.
    pub fn execute_capability_operation<Spec, I>(
        self,
        required: &RequiredWorkflowOperation,
        intent: I,
        key: &<Binding<P::Schema, I> as ApplicationMutationBinding<P::Schema>>::IdempotencyKey,
    ) -> Result<WorthQuerySessionCommit<MutationResult<P::Schema, I>>, OperationDenial<P::Schema, I>>
    where
        Spec: ApplicationWorkflowSpec<Schema = P::Schema>,
        I: ApplicationMutationIntent<P::Schema> + Clone + Send + Sync,
        Binding<P::Schema, I>: ApplicationCapabilityMutationBinding<P::Schema, SourceExpectation = NoApplicationMutationSource>,
        <Binding<P::Schema, I> as ApplicationMutationBinding<P::Schema>>::Input:
            Clone + Send + Sync + ApplicationCapabilityRequest<
                P::Schema,
                <Binding<P::Schema, I> as ApplicationCapabilityMutationBinding<P::Schema>>::Capability,
                Scope = <<Binding<P::Schema, I> as ApplicationMutationBinding<P::Schema>>::ScopeBinding as ApplicationMutationScopeBinding<P::Schema>>::Scope,
            >,
        <Binding<P::Schema, I> as ApplicationMutationBinding<P::Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<P::Schema, <Binding<P::Schema, I> as ApplicationMutationBinding<P::Schema>>::PrincipalIdentity>,
{
        let labeled = self.0;
        let committed = labeled
            .session
            .workflows()
            .execute_capability_operation::<Spec, I>(required, intent, key)?;
        Ok(labeled.record_commit(committed))
    }
}

impl<P: InstallableProgram> OwnedLabeledSessionWorkflows<'_, P>
where
    P::Schema: 'static,
{
    /// [`LabeledSessionWorkflows::enroll_birth`] on the owned session.
    pub fn enroll_birth<Spec, Role, Intent>(
        self,
        definition: PublishedWorkflowDefinitionRef,
        intent: Intent,
        idempotency_key: &<Binding<P::Schema, Intent> as ApplicationMutationBinding<P::Schema>>::IdempotencyKey,
    ) -> Result<Birth<P::Schema, Intent>, WorthQueryOwnedSessionDenial<BirthDenial<P::Schema, Intent>>>
    where
        Spec: ApplicationWorkflowSpec<Schema = P::Schema>,
        Role: WorthQueryApplicationOutputRole<
            Schema = P::Schema,
            Contract = <Binding<P::Schema, Intent> as ApplicationMutationBinding<P::Schema>>::Output,
            Action = WorthQueryCreateOutput,
        >,
        Intent: ApplicationMutationIntent<P::Schema> + Clone + Send + Sync,
        Binding<P::Schema, Intent>: ApplicationCapabilityMutationBinding<
            P::Schema,
            SourceExpectation = NoApplicationMutationSource,
        >,
        <Binding<P::Schema, Intent> as ApplicationMutationBinding<P::Schema>>::Input: Clone
            + Send
            + Sync
            + ApplicationCapabilityRequest<
                P::Schema,
                <Binding<P::Schema, Intent> as ApplicationCapabilityMutationBinding<P::Schema>>::Capability,
                Scope = <<Binding<P::Schema, Intent> as ApplicationMutationBinding<P::Schema>>::ScopeBinding
                    as ApplicationMutationScopeBinding<P::Schema>>::Scope,
            >,
        <Binding<P::Schema, Intent> as ApplicationMutationBinding<P::Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                P::Schema,
                <Binding<P::Schema, Intent> as ApplicationMutationBinding<P::Schema>>::PrincipalIdentity,
            >,
{
        let OwnedLabeledSession { session, label } = self.0;
        session.try_with_session(|session| {
            LabeledSession { session, label }
                .workflows()
                .enroll_birth::<Spec, Role, Intent>(definition, intent, idempotency_key)
        })
    }

    /// [`LabeledSessionWorkflows::execute_operation`] on the owned session.
    pub fn execute_operation<Spec, I>(
        self,
        required: &RequiredWorkflowOperation,
        intent: I,
        key: &<Binding<P::Schema, I> as ApplicationMutationBinding<P::Schema>>::IdempotencyKey,
    ) -> Result<
        WorthQuerySessionCommit<MutationResult<P::Schema, I>>,
        WorthQueryOwnedSessionDenial<OperationDenial<P::Schema, I>>,
    >
    where
        Spec: ApplicationWorkflowSpec<Schema = P::Schema>,
        I: ApplicationMutationIntent<P::Schema> + Clone + Send + Sync,
        Binding<P::Schema, I>: ApplicationMutationBinding<P::Schema, SourceExpectation = NoApplicationMutationSource>
            + ApplicationMutationAdmissionBinding<
                P::Schema,
                Admission = ApplicationConventionalAdmission,
            >,
        <Binding<P::Schema, I> as ApplicationMutationBinding<P::Schema>>::Input:
            Clone + Send + Sync,
        <Binding<P::Schema, I> as ApplicationMutationBinding<P::Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                P::Schema,
                <Binding<P::Schema, I> as ApplicationMutationBinding<P::Schema>>::PrincipalIdentity,
            >,
    {
        let OwnedLabeledSession { session, label } = self.0;
        session.try_with_session(|session| {
            LabeledSession { session, label }
                .workflows()
                .execute_operation::<Spec, I>(required, intent, key)
        })
    }

    /// [`LabeledSessionWorkflows::execute_capability_operation`] on the owned session.
    pub fn execute_capability_operation<Spec, I>(
        self,
        required: &RequiredWorkflowOperation,
        intent: I,
        key: &<Binding<P::Schema, I> as ApplicationMutationBinding<P::Schema>>::IdempotencyKey,
    ) -> Result<WorthQuerySessionCommit<MutationResult<P::Schema, I>>, WorthQueryOwnedSessionDenial<OperationDenial<P::Schema, I>>>
    where
        Spec: ApplicationWorkflowSpec<Schema = P::Schema>,
        I: ApplicationMutationIntent<P::Schema> + Clone + Send + Sync,
        Binding<P::Schema, I>: ApplicationCapabilityMutationBinding<P::Schema, SourceExpectation = NoApplicationMutationSource>,
        <Binding<P::Schema, I> as ApplicationMutationBinding<P::Schema>>::Input:
            Clone + Send + Sync + ApplicationCapabilityRequest<
                P::Schema,
                <Binding<P::Schema, I> as ApplicationCapabilityMutationBinding<P::Schema>>::Capability,
                Scope = <<Binding<P::Schema, I> as ApplicationMutationBinding<P::Schema>>::ScopeBinding as ApplicationMutationScopeBinding<P::Schema>>::Scope,
            >,
        <Binding<P::Schema, I> as ApplicationMutationBinding<P::Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<P::Schema, <Binding<P::Schema, I> as ApplicationMutationBinding<P::Schema>>::PrincipalIdentity>,
{
        let OwnedLabeledSession { session, label } = self.0;
        session.try_with_session(|session| {
            LabeledSession { session, label }
                .workflows()
                .execute_capability_operation::<Spec, I>(required, intent, key)
        })
    }
}
