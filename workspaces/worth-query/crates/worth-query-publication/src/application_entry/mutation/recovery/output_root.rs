//! Admission and progression of retained program output sources.

use worth_query_declaration::facade::application_operation::{
    ApplicationMutationBinding, ApplicationMutationIntent, ApplicationMutationScopeResolution,
};
use worth_query_declaration::facade::application_program::{
    ApplicationDiscoveredOutputRoot, ApplicationOutputGraphShape, ApplicationProgramDefinition,
    ApplicationProgramOutputsShape, ApplicationRequiredOutputRoot,
};
use worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase;
use worth_query_execution::facade::application_installation::{
    WorthQueryProgramApplicationRuntime, WorthQuerySelectedProgramOwner,
    WorthQueryUnpublishedProgramOutputSource,
};
use worth_query_execution::facade::domain_computation::WorthQueryProductUnpublishedRecoveryReleaseFailure;
use worth_query_execution::facade::primary_graph::{
    WorthQueryApplicationDiscoveredOutputConnection, WorthQueryApplicationRequiredOutputConnection,
    WorthQueryManagedApplicationRecoveryDenial, WorthQueryOutputDemandDenial,
};
use worth_query_execution::facade::product::WorthQueryProductBranch;
use worth_query_execution::publication_boundary::WorthQueryBoundProgramRecoverySource;
use worth_query_installation::facade::ApplicationSchema;

use super::super::authorization::{PreparedMutation, WorthQueryBindingAdmission};
use super::super::performed_source::recovery::{
    ProgramSourceRecoveryPhase, WorthQueryProgramSourceRecoveryProgress,
};
use super::{
    WorthQueryApplicationMutationRequestWithIdempotency, WorthQueryApplicationRecoveryRequestDenial,
};
use crate::application_entry::WorthQueryApplicationRequestMutationDenial;

type RootConnection<Schema, Root> = <<Root as ApplicationOutputGraphShape<Schema>>::RootConnection as worth_query_declaration::facade::application_program::ApplicationConnectionShape<Schema>>::Binding;

pub(in crate::application_entry::mutation) struct MutationRecoveryRoot<'a> {
    pub(in crate::application_entry::mutation) phase: &'a mut ProgramSourceRecoveryPhase,
    pub(in crate::application_entry::mutation) prior_cleanup:
        &'a mut Vec<WorthQueryProductUnpublishedRecoveryReleaseFailure>,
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
    Intent::Binding: worth_query_declaration::facade::application_operation::ApplicationMutationAdmissionBinding<Schema>,
    <Intent::Binding as worth_query_declaration::facade::application_operation::ApplicationMutationAdmissionBinding<Schema>>::Admission: crate::application_entry::mutation::authorization::WorthQueryBindingAdmission<Schema, Intent::Binding>,
    <Intent::Binding as ApplicationMutationBinding<Schema>>::Input: Clone + Send + Sync,
    <Intent::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding:
        ApplicationMutationScopeResolution<
            Schema,
            <Intent::Binding as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
        >,
{
    pub(in crate::application_entry::mutation) fn authorize_output_recovery<Program>(
        &self,
        staged: crate::application_entry::mutation::staged::WorthQueryStagedMutation<Schema, Intent>,
        phase: &WorthQueryAdvancementPhase<'_>,
        application: &'application WorthQueryProgramApplicationRuntime<Schema, Program>,
        source: Option<&WorthQueryUnpublishedProgramOutputSource>,
        validate_source: impl FnOnce(
            &WorthQuerySelectedProgramOwner<'_, Schema>,
            &WorthQueryBoundProgramRecoverySource<'_>,
            WorthQueryProductBranch,
        ) -> Result<(), WorthQueryOutputDemandDenial>,
    ) -> Result<PreparedMutation<Schema, Intent::Binding>, WorthQueryApplicationRecoveryRequestDenial>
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
        let owner = application.selected_program_owner(&selected).map_err(
            crate::application_entry::mutation::selected_program::map_selected_program_owner_denial,
        )?;
        if let Some(declared) = self.compiled_action {
            owner
                .resolve_declared_action::<Intent::Binding>(declared)
                .map_err(WorthQueryApplicationRecoveryRequestDenial::Action)?;
        }
        let identities = self.identities()?;
        // Only bind the original source proof. The retained native attempt owns
        // its original facts; pending_source must not author another candidate.
        let mut prepared = <Intent::Binding as worth_query_declaration::facade::application_operation::ApplicationMutationAdmissionBinding<Schema>>::Admission::prepare_selected(
            phase,
            self,
            &identities,
            staged,
            &selected,
        )?;
        if let Some(source) = source {
            let bound = source.bind_recovery_idempotency(
                &worth_query_execution::publication_boundary::program_publication_access(),
                prepared.idempotency,
            );
            validate_source(&owner, &bound, self.request.branch).map_err(|cause| {
                WorthQueryApplicationRecoveryRequestDenial::Recovery(
                    WorthQueryManagedApplicationRecoveryDenial::Demand(cause),
                )
            })?;
            prepared.idempotency = bound.idempotency();
        }
        self.check_recovery_liveness()?;
        Ok(prepared)
    }

    pub(in crate::application_entry::mutation) fn advance_output_recovery(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        root: MutationRecoveryRoot<'_>,
        prepared: PreparedMutation<Schema, Intent::Binding>,
    ) -> Result<WorthQueryProgramSourceRecoveryProgress, WorthQueryApplicationRecoveryRequestDenial> {
        root.phase
            .advance(phase, self.request.application, &prepared.admission,
                     prepared.idempotency, root.prior_cleanup)
            .map_err(WorthQueryApplicationRecoveryRequestDenial::Recovery)
    }

    pub(in crate::application_entry::mutation) fn read_output_recovery(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        prepared: &PreparedMutation<Schema, Intent::Binding>,
    ) -> Result<
        worth_query_execution::facade::primary_graph::WorthQueryApplicationIdempotencyResolution,
        WorthQueryApplicationRecoveryRequestDenial,
    > {
        let read = self.read_recovery_idempotency(phase, prepared)?;
        self.check_recovery_liveness()?;
        Ok(read.into_resolution())
    }

    pub(in crate::application_entry::mutation) fn confirm_output_recovery<Program>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        application: &WorthQueryProgramApplicationRuntime<Schema, Program>,
        prepared: &PreparedMutation<Schema, Intent::Binding>,
        carrier: &worth_query_execution::facade::application_installation::WorthQueryRecoveredProgramOutputSource,
        performed: &worth_query_execution::facade::primary_graph::WorthQueryManagedApplicationRecoveryPerformed,
    ) -> Result<
        worth_query_execution::facade::primary_graph::WorthQueryOutputSourceEvidence,
        WorthQueryApplicationRecoveryRequestDenial,
    >
    where
        Program: ApplicationProgramDefinition<Schema>,
        Program::Outputs: ApplicationProgramOutputsShape<Schema>,
    {
        let resolution = self.read_output_recovery(phase, prepared)?;
        super::recorded_publication::confirm(resolution, |recorded| {
            application.confirm_performed_program_source(
                &worth_query_execution::publication_boundary::program_publication_access(),
                carrier,
                performed,
                recorded,
                prepared.admission.operation_scope_binding().scope(),
            )
        })
    }

    pub(in crate::application_entry) fn authorize_fixed_source<Program, Root>(
        &self,
        staged: crate::application_entry::mutation::staged::WorthQueryStagedMutation<Schema, Intent>,
        phase: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<'_>,
        application: &'application WorthQueryProgramApplicationRuntime<Schema, Program>,
        source: Option<&worth_query_execution::facade::application_installation::WorthQueryUnpublishedProgramOutputSource>,
    ) -> Result<PreparedMutation<Schema, Intent::Binding>, WorthQueryApplicationRecoveryRequestDenial>
    where Program: ApplicationProgramDefinition<Schema>, Program::Outputs: ApplicationProgramOutputsShape<Schema>,
        Root: ApplicationOutputGraphShape<Schema> + ApplicationRequiredOutputRoot,
        RootConnection<Schema, Root>: WorthQueryApplicationRequiredOutputConnection<Schema>,
        Intent::Binding: worth_query_execution::facade::primary_graph::WorthQueryApplicationRequiredOutputSource<Schema, RootConnection<Schema, Root>>,
    {
        self.authorize_output_recovery(staged, phase, application, source, |owner, bound, branch| {
            application.validate_unpublished_required_source::<Root, Intent::Binding>(
                &worth_query_execution::publication_boundary::program_publication_access(),
                owner, bound, branch,
            )
        })
    }

    pub(in crate::application_entry) fn authorize_discovered_source<
        Program,
        Root,
    >(
        &self,
        staged: crate::application_entry::mutation::staged::WorthQueryStagedMutation<Schema, Intent>,
        phase: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<
            '_,
        >,
        application: &'application WorthQueryProgramApplicationRuntime<Schema, Program>,
        source: Option<&worth_query_execution::facade::application_installation::WorthQueryUnpublishedProgramOutputSource>,
    ) -> Result<PreparedMutation<Schema, Intent::Binding>, WorthQueryApplicationRecoveryRequestDenial>
    where
        Program: ApplicationProgramDefinition<Schema>,
        Program::Outputs: ApplicationProgramOutputsShape<Schema>,
        Root: ApplicationOutputGraphShape<Schema> + ApplicationDiscoveredOutputRoot,
        RootConnection<Schema, Root>:
            WorthQueryApplicationDiscoveredOutputConnection<Schema, Source = Intent::Binding>,
    {
        self.authorize_output_recovery(staged, phase, application, source, |owner, bound, branch| {
            application.validate_unpublished_discovered_source::<Root, Intent::Binding>(
                &worth_query_execution::publication_boundary::program_publication_access(),
                owner, bound, branch,
            )
        })
    }
}
