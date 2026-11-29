//! One authored read contract geometry, bound independently to each concrete read capability.
pub use super::super::declaration::*;
use super::encoded;
pub use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
pub fn read<C: ReadCapability, O>(
    cap: ApplicationCapabilityRef<DocumentRetentionSchema, C>,
    op: ApplicationOperationRef<DocumentRetentionSchema, O, WorkflowReadInput>,
) -> ApplicationCapabilityContract<DocumentRetentionSchema, C, O, WorkflowReadInput>
where
    O: ApplicationOperationMarkerIdentity<
        DocumentRetentionSchema,
        InputBinding = WorkflowReadInputBinding,
    >,
{
    for_input(cap, op, C::ACTION)
}

pub fn for_input<C, O, Input>(
    cap: ApplicationCapabilityRef<DocumentRetentionSchema, C>,
    op: ApplicationOperationRef<DocumentRetentionSchema, O, Input>,
    action: &str,
) -> ApplicationCapabilityContract<DocumentRetentionSchema, C, O, Input>
where
    O: ApplicationOperationMarkerIdentity<DocumentRetentionSchema>,
    O::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
{
    ApplicationCapabilityContractBuilder::new(cap,op,WorkflowAuthoringGrant::reference())
    .target(ApplicationCapabilityTargetDefinition::new(
        ApplicationCapabilityValueBinding::new(select_field::<_, _, _, String, _, _>(WorkflowGrants, WorkflowAuthoringGrant, WorkflowAuthoringGrantFacts, "WorkflowGrantActionField"),encoded(action.to_owned())).unwrap(),
        ApplicationCapabilityRelationBinding::from_reference(WorkflowGrantResource::reference()),
        ApplicationCapabilityRelationDimension::not_applicable(),ApplicationCapabilityFieldDimension::not_applicable(),
        ApplicationCapabilityValueBinding::new(select_field::<_, _, _, String, _, _>(WorkflowGrants, WorkflowAuthoringGrant, WorkflowAuthoringGrantFacts, "WorkflowGrantPurposeField"),encoded("reviewed-document".to_owned())).unwrap()))
    .constraints(ApplicationCapabilityConstraintDefinition::new(
        ApplicationCapabilityMagnitudeDimension::not_applicable(),ApplicationCapabilityCardinalityDimension::One,
        ApplicationCapabilityCurrentnessDefinition::new(
            ApplicationCapabilityValueBinding::new(select_field::<_, _, _, String, _, _>(WorkflowGrants, WorkflowAuthoringGrant, WorkflowAuthoringGrantFacts, "WorkflowGrantStatusField"),encoded("active".to_owned())).unwrap(),
            ApplicationCapabilityWorkflowDefinition::new(
                ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, String, _, _>(WorkflowGrants, WorkflowAuthoringGrant, WorkflowAuthoringGrantFacts, "WorkflowGrantWorkflowField")).unwrap(),
                ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, String, _, _>(crate::facade::document_retention_model::record_history::RetentionModel, Document, crate::facade::document_retention_model::record_history::DocumentFacts, "DocumentIdentityField")).unwrap()),
            ApplicationCapabilityValidityDefinition::new(ApplicationCapabilityValidityTimeline::UnixEpochSeconds,
                ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, u64, _, _>(WorkflowGrants, WorkflowAuthoringGrant, WorkflowAuthoringGrantFacts, "WorkflowGrantNotBeforeField")).unwrap(),
                ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, u64, _, _>(WorkflowGrants, WorkflowAuthoringGrant, WorkflowAuthoringGrantFacts, "WorkflowGrantNotAfterField")).unwrap())),WorkflowReadContext::reference()))
    .delegation(ApplicationCapabilityDelegationDefinition::new(
        ApplicationCapabilityRelationBinding::from_reference(WorkflowGrantParent::reference()),
        ApplicationCapabilityRelationBinding::from_reference(WorkflowGrantGrantor::reference()),
        ApplicationCapabilityRelationBinding::from_reference(WorkflowGrantGrantee::reference()),
        ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, u64, _, _>(WorkflowGrants, WorkflowAuthoringGrant, WorkflowAuthoringGrantFacts, "WorkflowGrantDelegationLimitField")).unwrap(),WorkflowReadProvenance::reference()))
    .composition(super::super::contract::composition())
    .elevation(ApplicationCapabilityElevationRule::not_applicable()).build()
}
