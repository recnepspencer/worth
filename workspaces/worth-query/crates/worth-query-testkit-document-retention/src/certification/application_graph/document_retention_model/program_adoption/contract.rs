//! Installed adoption capability over the fixture's real grant model.
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
pub fn contract() -> ApplicationCapabilityContract<
    DocumentRetentionSchema,
    ProgramAdoptionCapability,
    ProgramAdoptionOperation,
    ProgramAdoptionInput,
> {
    ApplicationCapabilityContractBuilder::new(
        ProgramAdoptionCapability::reference(),
        ProgramAdoptionOperation::reference(),
        WorkflowAuthoringGrant::reference(),
    )
    .target(ApplicationCapabilityTargetDefinition::new(
        ApplicationCapabilityValueBinding::new(
            select_field::<_, _, _, String, _, _>(
                WorkflowGrants,
                WorkflowAuthoringGrant,
                WorkflowAuthoringGrantFacts,
                "WorkflowGrantActionField",
            ),
            encoded("adopt-program"),
        )
        .unwrap(),
        ApplicationCapabilityRelationBinding::from_reference(WorkflowGrantResource::reference()),
        ApplicationCapabilityRelationDimension::bound(WorkflowGrantRelated::reference()),
        ApplicationCapabilityFieldDimension::not_applicable(),
        ApplicationCapabilityValueBinding::new(
            select_field::<_, _, _, String, _, _>(
                WorkflowGrants,
                WorkflowAuthoringGrant,
                WorkflowAuthoringGrantFacts,
                "WorkflowGrantPurposeField",
            ),
            encoded("reviewed-document"),
        )
        .unwrap(),
    ))
    .constraints(ApplicationCapabilityConstraintDefinition::new(
        ApplicationCapabilityMagnitudeDimension::not_applicable(),
        ApplicationCapabilityCardinalityDimension::One,
        ApplicationCapabilityCurrentnessDefinition::new(
            ApplicationCapabilityValueBinding::new(
                select_field::<_, _, _, String, _, _>(
                    WorkflowGrants,
                    WorkflowAuthoringGrant,
                    WorkflowAuthoringGrantFacts,
                    "WorkflowGrantStatusField",
                ),
                encoded("active"),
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
                    WorkflowGrants,
                    WorkflowAuthoringGrant,
                    WorkflowAuthoringGrantFacts,
                    "WorkflowGrantWorkflowField",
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
                    RetentionModel,
                    Document,
                    DocumentFacts,
                    "DocumentIdentityField",
                ))
                .unwrap(),
            ),
            ApplicationCapabilityValidityDefinition::new(
                ApplicationCapabilityValidityTimeline::UnixEpochSeconds,
                ApplicationCapabilityFieldBinding::from_reference(
                    select_field::<_, _, _, u64, _, _>(
                        WorkflowGrants,
                        WorkflowAuthoringGrant,
                        WorkflowAuthoringGrantFacts,
                        "WorkflowGrantNotBeforeField",
                    ),
                )
                .unwrap(),
                ApplicationCapabilityFieldBinding::from_reference(
                    select_field::<_, _, _, u64, _, _>(
                        WorkflowGrants,
                        WorkflowAuthoringGrant,
                        WorkflowAuthoringGrantFacts,
                        "WorkflowGrantNotAfterField",
                    ),
                )
                .unwrap(),
            ),
        ),
        WorkflowDefinitionAuthoringContext::reference(),
    ))
    .delegation(ApplicationCapabilityDelegationDefinition::new(
        ApplicationCapabilityRelationBinding::from_reference(WorkflowGrantParent::reference()),
        ApplicationCapabilityRelationBinding::from_reference(WorkflowGrantGrantor::reference()),
        ApplicationCapabilityRelationBinding::from_reference(WorkflowGrantGrantee::reference()),
        ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, u64, _, _>(
            WorkflowGrants,
            WorkflowAuthoringGrant,
            WorkflowAuthoringGrantFacts,
            "WorkflowGrantDelegationLimitField",
        ))
        .unwrap(),
        WorkflowDefinitionAuthoringProvenance::reference(),
    ))
    .composition(composition())
    .elevation(ApplicationCapabilityElevationRule::not_applicable())
    .build()
}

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
            ApplicationCapabilityDistinctActorRule::not_applicable(), worth_query_decl::facade::application_capability::ApplicationCapabilityRecordedActorRule::not_applicable()),
        ApplicationCapabilityPropagationComposition::new(
            ApplicationCapabilityDelegationRule::forbidden(),
            ApplicationCapabilityDisclosureRule::not_applicable(),
        ),
    )
}
