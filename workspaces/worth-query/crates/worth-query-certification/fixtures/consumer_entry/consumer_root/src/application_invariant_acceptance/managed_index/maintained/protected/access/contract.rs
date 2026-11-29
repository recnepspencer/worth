//! Schema-bound fixture for managed_index::maintained::protected::access.
//! The installed capability contract binds action, purpose, scope, currentness and disclosure.
use super::grants::*;
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
pub(super) fn definition(
) -> ApplicationCapabilityContract<Catalog, ReadBoxes, InspectBoxes, ReadAccess> {
    let path = ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
        .forward(GrantGrantee::reference())
        .forward(GrantResource::reference())
        .allow(Directory::reference());
    ApplicationCapabilityContractBuilder::new(
        ReadBoxes::reference(),
        InspectBoxes::reference(),
        BoxGrant::reference(),
    )
    .target(ApplicationCapabilityTargetDefinition::new(
        ApplicationCapabilityValueBinding::new(
            select_field::<_, _, _, u64, _, _>(
                BoxGrantRecords,
                BoxGrant,
                BoxGrantFacts,
                "GrantAction",
            ),
            encoded(),
        )
        .unwrap(),
        ApplicationCapabilityRelationBinding::from_reference(GrantResource::reference()),
        ApplicationCapabilityRelationDimension::not_applicable(),
        ApplicationCapabilityFieldDimension::bound(select_field::<_, _, _, u64, _, _>(
            BoxGrantRecords,
            BoxGrant,
            BoxGrantFacts,
            "GrantDisclosure",
        ))
        .unwrap(),
        ApplicationCapabilityValueBinding::new(
            select_field::<_, _, _, u64, _, _>(
                BoxGrantRecords,
                BoxGrant,
                BoxGrantFacts,
                "GrantPurpose",
            ),
            encoded(),
        )
        .unwrap(),
    ))
    .constraints(ApplicationCapabilityConstraintDefinition::new(
        ApplicationCapabilityMagnitudeDimension::not_applicable(),
        ApplicationCapabilityCardinalityDimension::One,
        ApplicationCapabilityCurrentnessDefinition::new(
            ApplicationCapabilityValueBinding::new(
                select_field::<_, _, _, u64, _, _>(
                    BoxGrantRecords,
                    BoxGrant,
                    BoxGrantFacts,
                    "GrantStatus",
                ),
                encoded(),
            )
            .unwrap(),
            ApplicationCapabilityWorkflowDefinition::new(
                ApplicationCapabilityFieldBinding::from_reference(select_field::<
                    _,
                    _,
                    _,
                    String,
                    _,
                    _,
                >(
                    BoxGrantRecords,
                    BoxGrant,
                    BoxGrantFacts,
                    "GrantScope",
                ))
                .unwrap(),
                ApplicationCapabilityFieldBinding::from_reference(select_field::<
                    _,
                    _,
                    _,
                    String,
                    _,
                    _,
                >(
                    CatalogRecords,
                    Directory,
                    DirectoryFacts,
                    "DirectoryIdentity",
                ))
                .unwrap(),
            ),
            ApplicationCapabilityValidityDefinition::new(
                ApplicationCapabilityValidityTimeline::UnixEpochSeconds,
                ApplicationCapabilityFieldBinding::from_reference(
                    select_field::<_, _, _, u64, _, _>(
                        BoxGrantRecords,
                        BoxGrant,
                        BoxGrantFacts,
                        "GrantNotBefore",
                    ),
                )
                .unwrap(),
                ApplicationCapabilityFieldBinding::from_reference(
                    select_field::<_, _, _, u64, _, _>(
                        BoxGrantRecords,
                        BoxGrant,
                        BoxGrantFacts,
                        "GrantNotAfter",
                    ),
                )
                .unwrap(),
            ),
        ),
        BoxContext::reference(),
    ))
    .delegation(ApplicationCapabilityDelegationDefinition::new(
        ApplicationCapabilityRelationBinding::from_reference(GrantParent::reference()),
        ApplicationCapabilityRelationBinding::from_reference(GrantGrantor::reference()),
        ApplicationCapabilityRelationBinding::from_reference(GrantGrantee::reference()),
        ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, u64, _, _>(
            BoxGrantRecords,
            BoxGrant,
            BoxGrantFacts,
            "GrantDepth",
        ))
        .unwrap(),
        BoxProvenance::reference(),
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
                        select_field::<_, _, _, u64, _, _>(
                            BoxGrantRecords,
                            BoxGrant,
                            BoxGrantFacts,
                            "GrantDisclosure",
                        ),
                        [encoded()],
                    )
                    .unwrap(),
                ]),
            ]),
        ),
    ))
    .elevation(ApplicationCapabilityElevationRule::not_applicable())
    .build()
}
