use super::*;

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
    Intent: ApplicationMutationIntent<Schema> + Clone,
    IntentBinding<Schema, Intent>: ApplicationCapabilityMutationBinding<Schema>,
    <IntentBinding<Schema, Intent> as ApplicationMutationBinding<Schema>>::ScopeBinding:
        ApplicationMutationScopeResolution<
            Schema,
            <IntentBinding<Schema, Intent> as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
        >,
    MutationInput<Schema, Intent>: Clone
        + ApplicationCapabilityRequest<
            Schema,
            <IntentBinding<Schema, Intent> as ApplicationCapabilityMutationBinding<Schema>>::Capability,
            Scope = MutationScope<Schema, IntentBinding<Schema, Intent>>,
        >,
{
    pub fn prepare_workflow_collect_assessment<Spec>(
        self,
        workflow: impl Into<WorthQueryWorkflowVocabulary<'application, Schema, Spec>>,
        instance: PublishedWorkflowInstanceRef,
        node_path: impl Into<String>,
    ) -> WorkflowAdvancePreparationResult<'application, 'principal, 'scope, Schema, Spec, Intent>
    where
        Spec: ApplicationWorkflowSpec<Schema = Schema>,
    {
        let workflow = workflow.into();
        self.prepare_workflow_request(
            workflow,
            instance,
            WorkflowRequestedAction::CollectAssessment {
                node_path: node_path.into(),
            },
        )
    }
}

impl<'application, 'principal, 'scope, Schema, Spec, Operation, Input, Scope>
    WorthQueryWorkflowAdvanceRequest<
        'application,
        'principal,
        'scope,
        Schema,
        Spec,
        Operation,
        Input,
        Scope,
    >
where
    Schema: ApplicationSchema,
    Spec: ApplicationWorkflowSpec<Schema = Schema>,
    Operation: 'static,
    Input: Clone + Send + Sync + 'static,
{
    pub fn into_assessment_demand<Demand>(
        self,
        demand: Demand,
    ) -> Result<
        super::super::WorthQueryWorkflowAssessmentDemandRequest<
            'application,
            'principal,
            'scope,
            Schema,
            Spec,
            Demand,
        >,
        super::super::WorthQueryWorkflowAssessmentDemandPreparationDenial,
    >
    where
        Demand: worth_query_execution::facade::application_contribution::WorthQueryApplicationOutputDemand<Schema>,
{
        let required = match self.prepared {
            PreparedWorkflowAdvance::AwaitingAssessment(prepared) => prepared.into_required(),
            PreparedWorkflowAdvance::Transition { .. }
            | PreparedWorkflowAdvance::AwaitingCondition(_)
            | PreparedWorkflowAdvance::AwaitingOperation(_)
            | PreparedWorkflowAdvance::AwaitingProposal { .. }
            | PreparedWorkflowAdvance::AwaitingEvidence { .. }
            | PreparedWorkflowAdvance::AwaitingApproval { .. }
            | PreparedWorkflowAdvance::ReplayOnly { .. } => return Err(
                super::super::WorthQueryWorkflowAssessmentDemandPreparationDenial::not_assessment(),
            ),
        };
        super::super::WorthQueryWorkflowAssessmentDemandRequest::new(
            &crate::application_entry::WorthQueryApplicationRequest {
                application: self.application,
                principal: self.principal,
                scope: self.scope,
                branch: self.branch,
            },
            self.workflow,
            required,
            demand,
        )
    }

    pub fn into_assessment_demand_for<Demand>(
        self,
        expected: &RequiredWorkflowAssessment,
        demand: Demand,
    ) -> Result<
        super::super::WorthQueryWorkflowAssessmentDemandRequest<
            'application,
            'principal,
            'scope,
            Schema,
            Spec,
            Demand,
        >,
        super::super::WorthQueryWorkflowAssessmentDemandPreparationDenial,
    >
    where
        Demand: worth_query_execution::facade::application_contribution::WorthQueryApplicationOutputDemand<Schema>,
{
        let current = match &self.prepared {
            PreparedWorkflowAdvance::AwaitingAssessment(prepared) => prepared.required(),
            PreparedWorkflowAdvance::Transition { .. }
            | PreparedWorkflowAdvance::AwaitingCondition(_)
            | PreparedWorkflowAdvance::AwaitingOperation(_)
            | PreparedWorkflowAdvance::AwaitingProposal { .. }
            | PreparedWorkflowAdvance::AwaitingEvidence { .. }
            | PreparedWorkflowAdvance::AwaitingApproval { .. }
            | PreparedWorkflowAdvance::ReplayOnly { .. } => return Err(
                super::super::WorthQueryWorkflowAssessmentDemandPreparationDenial::not_assessment(),
            ),
        };
        if current != expected {
            return Err(
                super::super::WorthQueryWorkflowAssessmentDemandPreparationDenial::requirement_mismatch(),
            );
        }
        self.into_assessment_demand(demand)
    }

    pub fn accept_assessment<Query>(
        self,
        settlement: &super::super::WorthQueryWorkflowAssessmentDemandSettlement<Query>,
    ) -> Result<WorkflowProgressOutcome, WorthQueryWorkflowAssessmentAcceptanceDenial> {
        self.application
            .with_application_advancement(self.scope, |phase| {
                if WorthQueryWorkflowAdvanceAdapter::requested_instance(&self.prepared)
                    != settlement.required().instance()
                {
                    return Err(WorthQueryWorkflowAssessmentAcceptanceDenial::RequirementMismatch);
                }
                if let Some(replayed) = WorthQueryWorkflowAdvanceAdapter::resolve_assessment_replay(
                    &phase,
                    self.application,
                    &self.prepared,
                    settlement.required(),
                    settlement.owner_settlement().retained(),
                    settlement.owner_settlement().observed_source(),
                    settlement.posture(),
                    self.idempotency,
                )
                .map_err(WorthQueryWorkflowAssessmentAcceptanceDenial::Replay)?
                {
                    return Ok(replayed);
                }
                let prepared = match self.prepared {
                    PreparedWorkflowAdvance::AwaitingAssessment(prepared) => prepared,
                    PreparedWorkflowAdvance::Transition { .. }
                    | PreparedWorkflowAdvance::AwaitingCondition(_)
                    | PreparedWorkflowAdvance::AwaitingOperation(_)
                    | PreparedWorkflowAdvance::AwaitingProposal { .. }
                    | PreparedWorkflowAdvance::AwaitingEvidence { .. }
                    | PreparedWorkflowAdvance::AwaitingApproval { .. }
                    | PreparedWorkflowAdvance::ReplayOnly { .. } => {
                        return Err(
                            WorthQueryWorkflowAssessmentAcceptanceDenial::NotAwaitingAssessment,
                        )
                    }
                };
                if !same_requirement(prepared.required(), settlement.required()) {
                    return Err(WorthQueryWorkflowAssessmentAcceptanceDenial::RequirementMismatch);
                }
                WorthQueryWorkflowAdvanceAdapter::compare_and_commit_assessment(
                    &phase,
                    self.application,
                    prepared,
                    settlement.owner_settlement().retained(),
                    settlement.owner_settlement().observed_source(),
                    settlement.posture(),
                    self.idempotency,
                )
                .map_err(WorthQueryWorkflowAssessmentAcceptanceDenial::Attempt)
            })
            .unwrap_or_else(|cause| {
                Ok(WorkflowProgressOutcome::Application(
                    cause
                        .into_commit_outcome()
                        .landed()
                        .expect_err("request admission cannot commit"),
                ))
            })
    }
}

#[path = "assessment_collection/entry.rs"]
mod entry;
