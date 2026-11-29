//! The existing capability owner admits action, model, currentness and disclosure.
use super::{grants::*, *};
use worth_query_decl::facade::application_schema::fragment::select_field;
pub(super) fn definition(
) -> ApplicationCapabilityContract<Schema, ReadDomain, InspectDomain, ReadAccess> {
    let path = ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
        .forward(GrantGrantee::reference())
        .forward(GrantResource::reference())
        .allow(Model::reference());
    ApplicationCapabilityContractBuilder::new(
        ReadDomain::reference(),
        InspectDomain::reference(),
        Grant::reference(),
    )
    .target(ApplicationCapabilityTargetDefinition::new(
        ApplicationCapabilityValueBinding::new(select_field::<_, _, _, u64, _, _>(ProposalRecords, Grant, crate::proposal_acceptance::schema::storage_model::GrantFacts, "GrantAction"), encoded(1)).unwrap(),
        ApplicationCapabilityRelationBinding::from_reference(GrantResource::reference()),
        ApplicationCapabilityRelationDimension::not_applicable(),
        ApplicationCapabilityFieldDimension::bound(select_field::<_, _, _, u64, _, _>(ProposalRecords, Grant, crate::proposal_acceptance::schema::storage_model::GrantFacts, "GrantDisclosure")).unwrap(),
        ApplicationCapabilityValueBinding::new(select_field::<_, _, _, u64, _, _>(ProposalRecords, Grant, crate::proposal_acceptance::schema::storage_model::GrantFacts, "GrantPurpose"), encoded(1))
            .unwrap(),
    ))
    .constraints(ApplicationCapabilityConstraintDefinition::new(
        ApplicationCapabilityMagnitudeDimension::not_applicable(),
        ApplicationCapabilityCardinalityDimension::One,
        ApplicationCapabilityCurrentnessDefinition::new(
            ApplicationCapabilityValueBinding::new(select_field::<_, _, _, u64, _, _>(ProposalRecords, Grant, crate::proposal_acceptance::schema::storage_model::GrantFacts, "GrantStatus"), encoded(1))
                .unwrap(),
            ApplicationCapabilityWorkflowDefinition::new(
                ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, String, _, _>(ProposalRecords, Grant, crate::proposal_acceptance::schema::storage_model::GrantFacts, "GrantScope"))
                    .unwrap(),
                ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, String, _, _>(ProposalRecords, Model, crate::proposal_acceptance::schema::storage_model::ModelFacts, "ModelName"))
                    .unwrap(),
            ),
            ApplicationCapabilityValidityDefinition::new(
                ApplicationCapabilityValidityTimeline::UnixEpochSeconds,
                ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, u64, _, _>(ProposalRecords, Grant, crate::proposal_acceptance::schema::storage_model::GrantFacts, "GrantNotBefore"))
                .unwrap(),
                ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, u64, _, _>(ProposalRecords, Grant, crate::proposal_acceptance::schema::storage_model::GrantFacts, "GrantNotAfter"))
                .unwrap(),
            ),
        ),
        ReadContext::reference(),
    ))
    .delegation(ApplicationCapabilityDelegationDefinition::new(
        ApplicationCapabilityRelationBinding::from_reference(GrantParent::reference()),
        ApplicationCapabilityRelationBinding::from_reference(GrantGrantor::reference()),
        ApplicationCapabilityRelationBinding::from_reference(GrantGrantee::reference()),
        ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, u64, _, _>(ProposalRecords, Grant, crate::proposal_acceptance::schema::storage_model::GrantFacts, "GrantDepth")).unwrap(),
        ReadProvenance::reference(),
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
            ApplicationCapabilityDisclosureRule::permit([
                ApplicationCapabilityScopeGuard::requiring([
                    ApplicationCapabilityAcceptedValues::one_of(
                        select_field::<_, _, _, u64, _, _>(ProposalRecords, Grant, crate::proposal_acceptance::schema::storage_model::GrantFacts, "GrantDisclosure"),
                        [encoded(1)],
                    )
                    .unwrap(),
                ]),
            ]),
        ),
    ))
    .elevation(ApplicationCapabilityElevationRule::not_applicable())
    .build()
}
