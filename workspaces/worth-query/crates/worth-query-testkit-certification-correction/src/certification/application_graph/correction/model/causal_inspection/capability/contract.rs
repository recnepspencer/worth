//! The existing grant graph admits one current diagnostic classification.
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
pub(super) fn definition(
) -> ApplicationCapabilityContract<NumericSchema, Inspect, InspectCausalEvidence, Input> {
    let allow = ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
        .forward(GrantGrantor::reference())
        .forward(GrantResource::reference())
        .allow(Number::reference());
    ApplicationCapabilityContractBuilder::new(
        Inspect::reference(),
        InspectCausalEvidence::reference(),
        Grant::reference(),
    )
    .target(ApplicationCapabilityTargetDefinition::new(
        ApplicationCapabilityValueBinding::new(select_field::<_, _, _, String, _, _>(NumericModel, crate::facade::certification::application_graph::correction::model::schema::storage_model::Grant, crate::facade::certification::application_graph::correction::model::schema::storage_model::GrantFacts, "GrantAction"), text("inspect"))
            .unwrap(),
        ApplicationCapabilityRelationBinding::from_reference(GrantResource::reference()),
        ApplicationCapabilityRelationDimension::not_applicable(),
        ApplicationCapabilityFieldDimension::bound(select_field::<_, _, _, String, _, _>(NumericModel, crate::facade::certification::application_graph::correction::model::schema::storage_model::Grant, crate::facade::certification::application_graph::correction::model::schema::storage_model::GrantFacts, "Disclosure")).unwrap(),
        ApplicationCapabilityValueBinding::new(select_field::<_, _, _, String, _, _>(NumericModel, crate::facade::certification::application_graph::correction::model::schema::storage_model::Grant, crate::facade::certification::application_graph::correction::model::schema::storage_model::GrantFacts, "GrantPurpose"), text("audit"))
            .unwrap(),
    ))
    .constraints(ApplicationCapabilityConstraintDefinition::new(
        ApplicationCapabilityMagnitudeDimension::not_applicable(),
        ApplicationCapabilityCardinalityDimension::One,
        ApplicationCapabilityCurrentnessDefinition::new(
            ApplicationCapabilityValueBinding::new(select_field::<_, _, _, String, _, _>(NumericModel, crate::facade::certification::application_graph::correction::model::schema::storage_model::Grant, crate::facade::certification::application_graph::correction::model::schema::storage_model::GrantFacts, "GrantStatus"), text("active"))
                .unwrap(),
            ApplicationCapabilityWorkflowDefinition::new(
                ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, String, _, _>(NumericModel, crate::facade::certification::application_graph::correction::model::schema::storage_model::Grant, crate::facade::certification::application_graph::correction::model::schema::storage_model::GrantFacts, "GrantScopeKey"))
                .unwrap(),
                ApplicationCapabilityFieldBinding::from_reference(select_field::<
                    _,
                    _,
                    _,
                    String,
                    _,
                    _,
                >(
                    NumericModel,
                    Number,
                    NumberFacts,
                    "Key",
                ))
                .unwrap(),
            ),
            ApplicationCapabilityValidityDefinition::new(
                ApplicationCapabilityValidityTimeline::UnixEpochSeconds,
                ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, u64, _, _>(NumericModel, crate::facade::certification::application_graph::correction::model::schema::storage_model::Grant, crate::facade::certification::application_graph::correction::model::schema::storage_model::GrantFacts, "GrantNotBefore"))
                .unwrap(),
                ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, u64, _, _>(NumericModel, crate::facade::certification::application_graph::correction::model::schema::storage_model::Grant, crate::facade::certification::application_graph::correction::model::schema::storage_model::GrantFacts, "GrantNotAfter"))
                .unwrap(),
            ),
        ),
        AdoptContext::reference(),
    ))
    .delegation(ApplicationCapabilityDelegationDefinition::new(
        ApplicationCapabilityRelationBinding::from_reference(GrantParent::reference()),
        ApplicationCapabilityRelationBinding::from_reference(GrantGrantor::reference()),
        ApplicationCapabilityRelationBinding::from_reference(GrantGrantee::reference()),
        ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, u64, _, _>(NumericModel, crate::facade::certification::application_graph::correction::model::schema::storage_model::Grant, crate::facade::certification::application_graph::correction::model::schema::storage_model::GrantFacts, "GrantDepth")).unwrap(),
        AdoptProvenance::reference(),
    ))
    .composition(ApplicationCapabilityComposition::new(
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
            ApplicationCapabilityRecordedActorRule::not_applicable(),
        ),
        ApplicationCapabilityPropagationComposition::new(
            ApplicationCapabilityDelegationRule::forbidden(),
            ApplicationCapabilityDisclosureRule::permit([
                ApplicationCapabilityScopeGuard::requiring([
                    ApplicationCapabilityAcceptedValues::one_of(
                        select_field::<_, _, _, String, _, _>(NumericModel, crate::facade::certification::application_graph::correction::model::schema::storage_model::Grant, crate::facade::certification::application_graph::correction::model::schema::storage_model::GrantFacts, "Disclosure"),
                        [text("calculation")],
                    )
                    .unwrap(),
                ]),
            ]),
        ),
    ))
    .elevation(ApplicationCapabilityElevationRule::not_applicable())
    .build()
}
