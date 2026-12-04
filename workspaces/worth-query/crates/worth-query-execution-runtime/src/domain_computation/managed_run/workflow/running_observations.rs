use super::*;

pub(in crate::domain_computation::managed_run) enum StageGraphCallDenial {
    ResourcesUnavailable,
    Binding(crate::domain_computation::WorthQueryGraphCallBindingDenial),
}

impl WorthQueryRunningWorkflow {
    pub fn resources(
        &self,
    ) -> &worth_query_admission::facade::resource_admission::WorthQueryAdmittedWorkflowResourcePlan
    {
        self.affinity.resources()
    }

    pub fn operation_resources(
        &self,
    ) -> &worth_query_admission::facade::resource_admission::WorthQueryAdmittedExecutionResourcePlan
    {
        self.affinity.operation_resources()
    }

    pub fn stage_resources_and_evidence(
        &self,
        stage_identity: &str,
    ) -> Option<(
        std::sync::Arc<worth_query_admission::facade::resource_admission::WorthQueryAdmittedExecutionResourcePlan>,
        WorthQueryExecutionResourceAttemptEvidence,
    )>{
        self.affinity
            .managed_stage_resources_and_evidence(stage_identity)
    }

    pub fn bind_stage_commit_call(
        &self,
        stage_identity: &str,
        graph_authorities: &[&worth_query_installation::facade::WorthQueryInstalledGraphParticipationAuthority],
        request: crate::domain_computation::WorthQueryGraphCommitCallRequest,
    ) -> Result<
        crate::domain_computation::WorthQueryGraphCommitCall,
        crate::domain_computation::WorthQueryGraphCallBindingDenial,
    > {
        let (resources, evidence) = self
            .affinity
            .managed_stage_resources_and_evidence(stage_identity)
            .ok_or(
                crate::domain_computation::WorthQueryGraphCallBindingDenial::ForeignResourceAttempt,
            )?;
        self.affinity.bind_graph_commit_call(
            graph_authorities,
            request,
            &evidence,
            resources.shared_envelope(),
        )
    }

    pub(crate) fn counters(&self) -> &WorthQueryManagedRunCounters {
        &self.counters
    }

    pub(crate) fn provider_session_description(&self) -> &str {
        self.affinity.provider_session_description()
    }

    pub(crate) fn installation_is_current(&self) -> bool {
        self.affinity.installation_is_current()
    }

    pub(crate) fn yield_is_installed(&self) -> bool {
        self.affinity
            .operation_resources()
            .envelope()
            .yield_contract()
            .is_some()
    }

    pub(crate) fn artifact_registry_evidence(&self) -> WorthQueryWorkflowArtifactRegistryEvidence {
        self.artifacts.registry().evidence()
    }

    pub(crate) fn stage_artifact_context(
        &self,
        stage_identity: &str,
    ) -> Result<
        Option<
            crate::domain_computation::provider_session::graph_provider::bounded_step::WorthQueryGraphProviderStepArtifactContext,
        >,
        crate::domain_computation::WorthQueryArtifactDenial,
    >{
        self.artifacts.production_authority(stage_identity).map(|authority| {
            authority.map(|authority| {
                crate::domain_computation::provider_session::graph_provider::bounded_step::WorthQueryGraphProviderStepArtifactContext::new(
                    authority,
                    Arc::clone(&self.provider_artifact_occurrences),
                )
            })
        })
    }

    pub(crate) fn stage_graph_support_matches(
        &self,
        stage_identity: &str,
        role: &str,
        expected: &worth_query_admission::facade::resource_admission::WorthQueryExecutionResourceSupport,
    ) -> bool {
        self.affinity
            .stage_graph_support_matches(stage_identity, role, expected)
    }

    pub fn artifacts(&self) -> WorthQueryManagedWorkflowArtifactAuthority<'_> {
        WorthQueryManagedWorkflowArtifactAuthority::new(&self.artifacts)
    }

    pub fn begin_stage_graph_execution(
        self,
        execution: &crate::domain_computation::primary_graph::application_contribution::request_execution::advancement::phase_custody::WorthQueryAdvancementPhase<'_>,

        stage_identity: &str,
        graph_authority: &worth_query_installation::facade::WorthQueryInstalledGraphParticipationAuthority,
        request: WorthQueryManagedGraphCallRequest,
    ) -> Result<
        crate::domain_computation::managed_run::WorthQueryActiveWorkflowGraphExecution,
        crate::domain_computation::managed_run::WorthQueryWorkflowGraphExecutionStartFailure,
    > {
        crate::domain_computation::managed_run::workflow_graph_execution_start::begin(
            execution,
            self,
            stage_identity,
            graph_authority,
            request,
        )
    }

    pub(in crate::domain_computation::managed_run) fn mint_stage_graph_provider_call(
        &self,
        stage_identity: &str,
        graph_authority: &worth_query_installation::facade::WorthQueryInstalledGraphParticipationAuthority,
        request: WorthQueryManagedGraphCallRequest,
    ) -> Result<crate::domain_computation::WorthQueryGraphProviderCall, StageGraphCallDenial> {
        let (resources, evidence) = self
            .affinity
            .managed_stage_resources_and_evidence(stage_identity)
            .ok_or(StageGraphCallDenial::ResourcesUnavailable)?;
        let request = WorthQueryGraphProviderCallRequest::workflow_stage(
            request.kind(),
            request.scope_identity(),
            stage_identity,
        )
        .with_managed_execution_snapshot(self.execution_snapshot_reference());
        self.affinity
            .bind_graph_provider_call(
                graph_authority,
                request,
                &evidence,
                resources.shared_envelope(),
            )
            .map_err(StageGraphCallDenial::Binding)
    }

    pub(crate) fn completed_evidence_authority(
        &self,
    ) -> &crate::domain_computation::WorthQueryExecutionBoundOperationAuthority {
        self.affinity.completed_evidence_authority()
    }

    pub(crate) fn completed_evidence_session(
        &self,
    ) -> &crate::domain_computation::WorthQueryExecutionProviderSession {
        self.affinity.completed_evidence_session()
    }
}
