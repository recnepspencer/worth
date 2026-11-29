use super::super::schema::{DocumentFacts, RetentionModel};
use super::declaration::{WorkflowAuthoringGrantFacts, WorkflowGrants};
use worth_query_decl::facade::application_schema::fragment::select_field;
pub use worth_query_host::facade::declaration::{
    application_capability::{
        ApplicationCapabilityActorComposition, ApplicationCapabilityAllowRule,
        ApplicationCapabilityCardinalityDimension, ApplicationCapabilityComposition, ApplicationCapabilityConflictRule,
        ApplicationCapabilityConstraintDefinition, ApplicationCapabilityContract, ApplicationCapabilityContractBuilder,
        ApplicationCapabilityCurrentnessDefinition, ApplicationCapabilityDecisionComposition,
        ApplicationCapabilityDelegationDefinition, ApplicationCapabilityDelegationRule, ApplicationCapabilityDenyRule,
        ApplicationCapabilityDisclosureRule, ApplicationCapabilityDistinctActorRule,
        ApplicationCapabilityElevationRule, ApplicationCapabilityFieldBinding, ApplicationCapabilityFieldDimension,
        ApplicationCapabilityGraphClause, ApplicationCapabilityGraphRule, ApplicationCapabilityMagnitudeDimension,
        ApplicationCapabilityPropagationComposition, ApplicationCapabilityRelationBinding,
        ApplicationCapabilityRelationDimension, ApplicationCapabilitySeparationOfDutyRule,
        ApplicationCapabilityTargetDefinition, ApplicationCapabilityValidityDefinition,
        ApplicationCapabilityValidityTimeline, ApplicationCapabilityValueBinding,
        ApplicationCapabilityWorkflowDefinition,
    },
    application_schema::{
        ApplicationAuthorizationPathBuilder, ApplicationEncodedScalarValue, ApplicationSchemaDeclarationBuilder,
        StringApplicationValueBinding,
    },
};

pub use super::super::schema::{Document, DocumentIdentityField, DocumentRetentionSchema, Principal};
pub use super::advance::{
    WorkflowAdvanceCapability, WorkflowAdvanceContext, WorkflowAdvanceInput, WorkflowAdvanceOperation,
    WorkflowAdvanceProvenance, WorkflowApprovalCapability,
};
pub use super::declaration::{
    WorkflowAuthoringGrant, WorkflowDefinitionAuthoringCapability, WorkflowDefinitionAuthoringContext,
    WorkflowDefinitionAuthoringInput, WorkflowDefinitionAuthoringOperation, WorkflowDefinitionAuthoringProvenance,
    WorkflowDocumentOwner, WorkflowGrantActionField, WorkflowGrantDelegationLimitField, WorkflowGrantGrantee,
    WorkflowGrantGrantor, WorkflowGrantNotAfterField, WorkflowGrantNotBeforeField, WorkflowGrantParent,
    WorkflowGrantPurposeField, WorkflowGrantRelated, WorkflowGrantResource, WorkflowGrantStatusField,
    WorkflowGrantWorkflowField, WorkflowInstanceStartCapability, WorkflowInstanceStartContext,
    WorkflowInstanceStartInput, WorkflowInstanceStartOperation, WorkflowInstanceStartProvenance,
};

pub fn install(
    schema: ApplicationSchemaDeclarationBuilder<DocumentRetentionSchema>,
) -> ApplicationSchemaDeclarationBuilder<DocumentRetentionSchema> {
    schema
        .capability(contract())
        .capability(start_contract())
        .capability(advance_contract())
        .capability(approval_contract())
}

#[path = "contract/advancement.rs"]
mod advancement;
pub use advancement::{advance_contract, approval_contract};

#[path = "contract/authoring.rs"]
mod authoring;
pub use authoring::{contract, start_contract};

pub fn composition() -> ApplicationCapabilityComposition {
    let allow = ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
        .forward(WorkflowDocumentOwner::reference())
        .allow(Document::reference());
    ApplicationCapabilityComposition::new(
        ApplicationCapabilityDecisionComposition::new(
            ApplicationCapabilityAllowRule::new(ApplicationCapabilityGraphRule::any([
                ApplicationCapabilityGraphClause::new(allow),
            ])),
            ApplicationCapabilityDenyRule::not_applicable(),
            ApplicationCapabilityConflictRule::not_applicable(),
        ),
        ApplicationCapabilityActorComposition::new(
            ApplicationCapabilitySeparationOfDutyRule::not_applicable(),
            ApplicationCapabilityDistinctActorRule::not_applicable(),
            worth_query_decl::facade::application_capability::ApplicationCapabilityRecordedActorRule::not_applicable(),
        ),
        ApplicationCapabilityPropagationComposition::new(
            ApplicationCapabilityDelegationRule::forbidden(),
            ApplicationCapabilityDisclosureRule::not_applicable(),
        ),
    )
}

pub fn encoded(value: &str) -> ApplicationEncodedScalarValue<StringApplicationValueBinding> {
    ApplicationEncodedScalarValue::try_new(value.to_owned()).expect("workflow capability fixture text must encode")
}

pub fn recorded_proposer_composition() -> ApplicationCapabilityComposition {
    use worth_query_decl::facade::application_capability::{
        ApplicationCapabilityRecordedActorRequirement, ApplicationCapabilityRecordedActorRule,
        ApplicationRecordedActorComparison, ApplicationWorkflowRecordedActorSource, ApplicationWorkflowRecordedRole,
    };
    let ordinary = composition();
    ApplicationCapabilityComposition::new(
        ordinary.decision().clone(),
        ApplicationCapabilityActorComposition::new(
            ApplicationCapabilitySeparationOfDutyRule::not_applicable(),
            ApplicationCapabilityDistinctActorRule::not_applicable(),
            ApplicationCapabilityRecordedActorRule::required(ApplicationCapabilityRecordedActorRequirement::new(
                ApplicationWorkflowRecordedActorSource::BoundProposal,
                ApplicationWorkflowRecordedRole::Proposer,
                ApplicationRecordedActorComparison::DifferentPrincipal,
            )),
        ),
        ordinary.propagation().clone(),
    )
}
