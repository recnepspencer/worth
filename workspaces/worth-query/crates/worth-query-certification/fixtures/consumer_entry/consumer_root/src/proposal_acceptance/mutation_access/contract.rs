//! The existing capability owner binds the edit to current model-scoped grant truth.
use super::{grants::*, *};
use worth_query_decl::facade::application_schema::fragment::select_field;
pub(super) fn definition(
) -> ApplicationCapabilityContract<Schema, EditRetention, retention::SetRetention, RetentionEdit> {
    let path = ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
        .forward(MutationGrantGrantee::reference())
        .forward(MutationGrantResource::reference())
        .allow(Model::reference());
    ApplicationCapabilityContractBuilder::new(
        EditRetention::reference(),
        retention::SetRetention::reference(),
        MutationGrant::reference(),
    )
    .target(ApplicationCapabilityTargetDefinition::new(
        ApplicationCapabilityValueBinding::new(select_field::<_, _, _, u64, _, _>(ProposalRecords, MutationGrant, crate::proposal_acceptance::schema::storage_model::MutationGrantFacts, "GrantAction"), encoded(2)).unwrap(),
        ApplicationCapabilityRelationBinding::from_reference(MutationGrantResource::reference()),
        ApplicationCapabilityRelationDimension::not_applicable(),
        ApplicationCapabilityFieldDimension::not_applicable(),
        ApplicationCapabilityValueBinding::new(select_field::<_, _, _, u64, _, _>(ProposalRecords, MutationGrant, crate::proposal_acceptance::schema::storage_model::MutationGrantFacts, "GrantPurpose"), encoded(1))
            .unwrap(),
    ))
    .constraints(ApplicationCapabilityConstraintDefinition::new(
        ApplicationCapabilityMagnitudeDimension::not_applicable(),
        ApplicationCapabilityCardinalityDimension::One,
        ApplicationCapabilityCurrentnessDefinition::new(
            ApplicationCapabilityValueBinding::new(select_field::<_, _, _, u64, _, _>(ProposalRecords, MutationGrant, crate::proposal_acceptance::schema::storage_model::MutationGrantFacts, "GrantStatus"), encoded(1))
                .unwrap(),
            ApplicationCapabilityWorkflowDefinition::new(
                ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, String, _, _>(ProposalRecords, MutationGrant, crate::proposal_acceptance::schema::storage_model::MutationGrantFacts, "GrantScope"))
                    .unwrap(),
                ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, String, _, _>(ProposalRecords, Model, crate::proposal_acceptance::schema::storage_model::ModelFacts, "ModelName"))
                    .unwrap(),
            ),
            ApplicationCapabilityValidityDefinition::new(
                ApplicationCapabilityValidityTimeline::UnixEpochSeconds,
                ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, u64, _, _>(ProposalRecords, MutationGrant, crate::proposal_acceptance::schema::storage_model::MutationGrantFacts, "GrantNotBefore"))
                .unwrap(),
                ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, u64, _, _>(ProposalRecords, MutationGrant, crate::proposal_acceptance::schema::storage_model::MutationGrantFacts, "GrantNotAfter"))
                .unwrap(),
            ),
        ),
        EditContext::reference(),
    ))
    .delegation(ApplicationCapabilityDelegationDefinition::new(
        ApplicationCapabilityRelationBinding::from_reference(MutationGrantParent::reference()),
        ApplicationCapabilityRelationBinding::from_reference(MutationGrantGrantor::reference()),
        ApplicationCapabilityRelationBinding::from_reference(MutationGrantGrantee::reference()),
        ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, u64, _, _>(ProposalRecords, MutationGrant, crate::proposal_acceptance::schema::storage_model::MutationGrantFacts, "GrantDepth")).unwrap(),
        EditProvenance::reference(),
    ))
    .composition(ApplicationCapabilityComposition::new(
        ApplicationCapabilityDecisionComposition::new(
            ApplicationCapabilityAllowRule::new(ApplicationCapabilityGraphRule::any([
                ApplicationCapabilityGraphClause::new(path),
            ])),
            ApplicationCapabilityDenyRule::not_applicable(),
            ApplicationCapabilityConflictRule::not_applicable(),
        ),
        ApplicationCapabilityActorComposition::new(
            ApplicationCapabilitySeparationOfDutyRule::not_applicable(),
            ApplicationCapabilityDistinctActorRule::not_applicable(),
            ApplicationCapabilityRecordedActorRule::not_applicable(),
        ),
        ApplicationCapabilityPropagationComposition::new(
            ApplicationCapabilityDelegationRule::forbidden(),
            ApplicationCapabilityDisclosureRule::not_applicable(),
        ),
    ))
    .elevation(ApplicationCapabilityElevationRule::not_applicable())
    .build()
}
