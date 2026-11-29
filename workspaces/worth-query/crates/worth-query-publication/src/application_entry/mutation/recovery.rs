//! Fresh request admission for an ordinary unpublished application.

use worth_query_declaration::facade::application_operation::{
    ApplicationMutationBinding, ApplicationMutationIntent, ApplicationMutationScopeResolution,
};
use worth_query_declaration::facade::application_program::ApplicationProgramDefinition;
use worth_query_execution::facade::application_installation::{
    WorthQueryProgramApplicationRuntime, WorthQueryProgramOwner,
};
use worth_query_execution::facade::domain_computation::WorthQueryProductUnpublishedRecovery;
use worth_query_execution::facade::primary_graph::{
    WorthQueryAdmittedIdempotencyRead, WorthQueryApplicationIdempotencyResolutionDenial,
    WorthQueryManagedApplicationRecoveryDenial, WorthQueryManagedApplicationRecoveryOutcome,
};
use worth_query_installation::facade::ApplicationSchema;

use super::{authorization::PreparedMutation, WorthQueryApplicationMutationRequestWithIdempotency};
use crate::application_entry::WorthQueryApplicationRequestMutationDenial;

/// A refusal before recovery performs a new product publication. The caller
/// retains its original recovery handle. Performed recovery and any subsequent
/// read, publication or cleanup failure remain in the recovery outcome instead.
#[derive(Debug)]
pub enum WorthQueryApplicationRecoveryRequestDenial {
    ReleasedOriginal(
        worth_query_execution::facade::primary_graph::WorthQueryReleasedApplicationEffect,
    ),
    ProductUnpublished(
        worth_query_execution::facade::primary_graph::WorthQueryProductUnpublishedApplication,
    ),
    /// Durable original meaning cannot promote process-local output custody.
    RecoveredCommitted(
        worth_query_execution::facade::primary_graph::WorthQueryRecoveredApplicationCommitReceipt,
    ),
    ProductPreparationPending(
        worth_query_execution::facade::primary_graph::WorthQueryProductPreparationPending,
    ),
    Action(worth_query_installation::facade::WorthQueryActionResolutionDenial),
    Request(WorthQueryApplicationRequestMutationDenial),
    /// Workflow control and transition-bound requests need their workflow owner.
    WorkflowUnsupported,
    Recovery(WorthQueryManagedApplicationRecoveryDenial),
    Idempotency(WorthQueryApplicationIdempotencyResolutionDenial),
}

impl WorthQueryApplicationRecoveryRequestDenial {
    pub(in crate::application_entry) fn advancement(
        cause: worth_query_execution::facade::application_contribution::WorthQueryAdvancementDenial,
    ) -> Self {
        Self::Recovery(WorthQueryManagedApplicationRecoveryDenial::ExecutionDenied(
            cause,
        ))
    }
}

impl From<WorthQueryApplicationRequestMutationDenial>
    for WorthQueryApplicationRecoveryRequestDenial
{
    fn from(denial: WorthQueryApplicationRequestMutationDenial) -> Self {
        let interruption = interruption::request_stop(&denial);
        if let Some(interruption) = interruption {
            return Self::advancement(interruption);
        }
        Self::Request(denial)
    }
}

impl<'application, 'principal, 'scope, 'key, Schema, Intent, SourcePreparation>
    WorthQueryApplicationMutationRequestWithIdempotency<
        'application,
        'principal,
        'scope,
        'key,
        Schema,
        Intent,
        SourcePreparation,
    >
where
    Schema: ApplicationSchema,
    Intent: ApplicationMutationIntent<Schema>,
    <Intent::Binding as ApplicationMutationBinding<Schema>>::Input: Clone + Send + Sync,
    <Intent::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding:
        ApplicationMutationScopeResolution<
            Schema,
            <Intent::Binding as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
        >,
{
    /// Continues an exact ordinary unpublished application under fresh current
    /// authorization. Supply the original intent, key and preconditions. The
    /// selected program must still own this action; no initial-owner fallback
    /// is used. This entrance never prepares a candidate or calls its handler.
    /// Source-bound actions also require their original checked row or result-set
    /// observation identity. A different source binding cannot replace it.
    ///
    /// A performed outcome remains performed even if its receipt read or
    /// subsequent publication/cleanup reports a failure. Retain that posture
    /// and use [`Self::resolve_idempotency_in_program`] for a fresh read.
    pub fn recover_unpublished_in_program<Program>(
        self,
        recovery: &WorthQueryProductUnpublishedRecovery,
        application: &'application WorthQueryProgramApplicationRuntime<Schema, Program>,
    ) -> Result<
        WorthQueryManagedApplicationRecoveryOutcome,
        WorthQueryApplicationRecoveryRequestDenial,
    >
    where
        Program: ApplicationProgramDefinition<Schema>,
    {
        let runtime = self.request.application;
        let scope = self.request.scope.clone();
        runtime
            .with_application_advancement(&scope, |phase| {
                let (request, staged) = self.stage();
                let (prepared, _) = request.authorize_recovery(staged, &phase, application)?;
                request.check_recovery_liveness()?;
                request
                    .request
                    .application
                    .recover_admitted_unpublished_application_in_advancement(
                        &phase,
                        recovery,
                        &prepared.admission,
                        prepared.idempotency,
                    )
                    .map_err(WorthQueryApplicationRecoveryRequestDenial::Recovery)
            })
            .map_err(WorthQueryApplicationRecoveryRequestDenial::advancement)?
    }

    /// Reads the original keyed outcome through fresh selected-program and
    /// request authorization, without preparing or executing a mutation.
    pub fn resolve_idempotency_in_program<Program>(
        self,
        application: &'application WorthQueryProgramApplicationRuntime<Schema, Program>,
    ) -> Result<WorthQueryAdmittedIdempotencyRead, WorthQueryApplicationRecoveryRequestDenial>
    where
        Program: ApplicationProgramDefinition<Schema>,
    {
        let runtime = self.request.application;
        let scope = self.request.scope.clone();
        runtime
            .with_application_advancement(&scope, |phase| {
                self.resolve_idempotency(&phase, application)
            })
            .map_err(WorthQueryApplicationRecoveryRequestDenial::advancement)?
    }

    /// Resolves the original admission against the caller's checked advancement.
    /// The result describes the record without resuming pending work.
    pub fn resolve_idempotency<Program>(
        self,
        phase: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<
            '_,
        >,
        application: &'application WorthQueryProgramApplicationRuntime<Schema, Program>,
    ) -> Result<WorthQueryAdmittedIdempotencyRead, WorthQueryApplicationRecoveryRequestDenial>
    where
        Program: ApplicationProgramDefinition<Schema>,
    {
        let (request, staged) = self.stage();
        let (prepared, _) = request.authorize_recovery(staged, phase, application)?;
        request.check_recovery_liveness()?;
        request.read_recovery_idempotency(phase, &prepared)
    }

    fn authorize_recovery<Program>(
        &self,
        staged: crate::application_entry::mutation::staged::WorthQueryStagedMutation<
            Schema,
            Intent,
        >,
        phase: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<
            '_,
        >,
        application: &'application WorthQueryProgramApplicationRuntime<Schema, Program>,
    ) -> Result<
        (
            PreparedMutation<Schema, Intent::Binding>,
            worth_query_declaration::facade::application_operation::ApplicationEncodedInput<
                <Intent::Binding as ApplicationMutationBinding<Schema>>::InputBinding,
            >,
        ),
        WorthQueryApplicationRecoveryRequestDenial,
    >
    where
        Program: ApplicationProgramDefinition<Schema>,
    {
        self.request
            .application
            .validate_application_advancement(phase)
            .map_err(|cause| {
                WorthQueryApplicationRecoveryRequestDenial::advancement(cause.into())
            })?;

        if <Intent::Binding as ApplicationMutationBinding<Schema>>::WORKFLOW_POSTURE.is_control()
            || <Intent::Binding as ApplicationMutationBinding<Schema>>::WORKFLOW_POSTURE.requires_workflow_authority()
            || self.has_workflow_binding()
        {
            return Err(WorthQueryApplicationRecoveryRequestDenial::WorkflowUnsupported);
        }
        self.check_recovery_liveness()?;
        if !std::ptr::eq(application.runtime(), self.request.application) {
            return Err(
                WorthQueryApplicationRequestMutationDenial::ApplicationProgramMismatch.into(),
            );
        }
        let selected = self
            .request
            .application
            .on_branch(self.request.branch)
            .select(phase)
            .map_err(WorthQueryApplicationRequestMutationDenial::ProductSelection)?;
        let owner = application
            .selected_program_owner(&selected)
            .map_err(super::selected_program::map_selected_program_owner_denial)?;
        if !owner.contains_action::<Intent::Binding>()
            || owner.owns_output_source(std::any::TypeId::of::<Intent::Binding>())
        {
            return Err(
                WorthQueryApplicationRequestMutationDenial::ApplicationProgramRequired.into(),
            );
        }
        let identities = self.identities()?;
        // Bind the original source identity and partition for recovery matching.
        // The retained attempt already owns its source facts: do not consume the
        // pending expectation into a fresh candidate or invoke the handler.
        let prepared =
            super::authorization::prepare_selected(phase, self, &identities, staged, &selected)
                .map_err(WorthQueryApplicationRecoveryRequestDenial::from)?;
        Ok((prepared, identities.encoded_input()))
    }

    pub(in crate::application_entry) fn authorize_owning_recovery<Program>(
        &self,
        staged: crate::application_entry::mutation::staged::WorthQueryStagedMutation<Schema, Intent>, phase: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<'_>, application: &'application WorthQueryProgramApplicationRuntime<Schema, Program>,
    ) -> Result<PreparedMutation<Schema, Intent::Binding>, WorthQueryApplicationRecoveryRequestDenial>
    where Program: ApplicationProgramDefinition<Schema>, Intent::Binding: worth_query_declaration::facade::application_operation::ApplicationMutationAdmissionBinding<Schema>,
    <Intent::Binding as worth_query_declaration::facade::application_operation::ApplicationMutationAdmissionBinding<Schema>>::Admission: super::authorization::WorthQueryBindingAdmission<Schema, Intent::Binding>{
        if Intent::Binding::WORKFLOW_POSTURE.is_control()
            || Intent::Binding::WORKFLOW_POSTURE.requires_workflow_authority()
            || self.has_workflow_binding()
        {
            return Err(WorthQueryApplicationRecoveryRequestDenial::WorkflowUnsupported);
        }
        self.check_recovery_liveness()?;
        let selected = self
            .request
            .application
            .on_branch(self.request.branch)
            .select(phase)
            .map_err(WorthQueryApplicationRequestMutationDenial::ProductSelection)?;
        let owner = application
            .selected_program_owner(&selected)
            .map_err(super::selected_program::map_selected_program_owner_denial)?;
        let declared = self
            .compiled_action
            .ok_or(WorthQueryApplicationRequestMutationDenial::ApplicationProgramRequired)?;
        owner
            .resolve_declared_action::<Intent::Binding>(declared)
            .map_err(WorthQueryApplicationRecoveryRequestDenial::Action)?;
        use worth_query_execution::facade::application_installation::WorthQueryProgramOwner;
        if owner.owns_output_source(std::any::TypeId::of::<Intent::Binding>()) {
            return Err(
                WorthQueryApplicationRequestMutationDenial::ApplicationProgramRequired.into(),
            );
        }
        let identities = self.identities()?;
        use super::authorization::WorthQueryBindingAdmission;
        <Intent::Binding as worth_query_declaration::facade::application_operation::ApplicationMutationAdmissionBinding<Schema>>::Admission::prepare_selected(phase, self, &identities, staged, &selected).map_err(Into::into)
    }

    pub(in crate::application_entry) fn read_recovery_idempotency(
        &self,
        phase: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<
            '_,
        >,
        prepared: &PreparedMutation<Schema, Intent::Binding>,
    ) -> Result<WorthQueryAdmittedIdempotencyRead, WorthQueryApplicationRecoveryRequestDenial> {
        self.request
            .application
            .validate_application_advancement(phase)
            .map_err(|cause| {
                WorthQueryApplicationRecoveryRequestDenial::advancement(cause.into())
            })?;
        self.request
            .application
            .resolve_admitted_application_idempotency(
                phase,
                &prepared.admission,
                prepared.idempotency,
            )
            .map_err(WorthQueryApplicationRecoveryRequestDenial::Idempotency)
    }

    pub(in crate::application_entry::mutation) fn check_recovery_liveness(
        &self,
    ) -> Result<(), WorthQueryApplicationRecoveryRequestDenial> {
        match self.request.scope.interruption() {
            Some(stop) => Err(WorthQueryApplicationRecoveryRequestDenial::advancement(
                worth_query_execution::facade::application_contribution::WorthQueryAdvancementDenial::Interrupted(match stop {
                    worth_query_admission::facade::authenticated_principal::WorthQueryRequestInterruption::Cancelled => worth_query_execution::facade::application_contribution::WorthQueryManagedComputationInterruption::Cancelled,
                    worth_query_admission::facade::authenticated_principal::WorthQueryRequestInterruption::DeadlineExceeded => worth_query_execution::facade::application_contribution::WorthQueryManagedComputationInterruption::DeadlineExceeded,
                }),
            )),
            None => Ok(()),
        }
    }
}

mod interruption;
pub(super) mod output_root;
#[cfg(test)]
use interruption::authorization_interruption;
pub(super) use interruption::request_stop;

#[cfg(test)]
mod cancellation_spelling {
    use super::*;
    use worth_query_execution::facade::{
        application_contribution::{
            WorthQueryAdvancementDenial as Denial,
            WorthQueryManagedComputationInterruption as Interruption,
        },
        primary_graph::WorthQueryOperationAuthorizationDenialKind as Authorization,
    };

    use worth_query_execution::facade::primary_graph::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;

    #[test]
    fn authorization_interruption_uses_the_opening_cause() {
        for (reader, opening) in [
            (Authorization::Stopped(Err(worth_query_execution::facade::primary_graph::WorthQueryProviderSessionControlStopKind::Cancelled)), Interruption::Cancelled),
            (
                Authorization::Stopped(Err(worth_query_execution::facade::primary_graph::WorthQueryProviderSessionControlStopKind::TimedOut)),
                Interruption::DeadlineExceeded,
            ),
        ] {
            assert_eq!(authorization_interruption(reader), Some(Denial::Interrupted(opening)));
            let mapped = WorthQueryApplicationRecoveryRequestDenial::advancement(
                authorization_interruption(reader).unwrap(),
            );
            assert!(matches!(mapped,
                WorthQueryApplicationRecoveryRequestDenial::Recovery(
                    WorthQueryManagedApplicationRecoveryDenial::ExecutionDenied(
                        Denial::Interrupted(cause))) if cause == opening));
        }
        assert!(authorization_interruption(Authorization::Refused(
            AuthorizationRefusal::ExplicitDenyRuleMatched
        ))
        .is_none());
    }
}

mod claims;

pub(super) mod recorded_publication;

worth_query_admission::query_denial_report!(
    WorthQueryApplicationRecoveryRequestDenial, "query.request.recovery", "The application recovery request was refused.",
    match {
        Self::Request(cause) => (from cause),
        Self::Idempotency(cause) => (from cause),
        Self::ReleasedOriginal(_) | Self::RecoveredCommitted(_) => (Conflict),
        Self::ProductUnpublished(_) | Self::ProductPreparationPending(_) => (Indeterminate),
        Self::WorkflowUnsupported => (InvalidInput),
        Self::Recovery(_) => (Unavailable),
        Self::Action(_) => (Defect),
    }
);
