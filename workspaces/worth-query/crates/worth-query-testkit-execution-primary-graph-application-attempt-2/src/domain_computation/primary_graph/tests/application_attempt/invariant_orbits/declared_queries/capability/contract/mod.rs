//! Install the complete grant contract; no test-issued authorization objects.
use worth_query_declaration::facade::application_schema::fragment::select_field;
use crate::domain_computation::primary_graph::tests::application_attempt::invariant_orbits::schema::*;
use crate::domain_computation::primary_graph::tests::application_attempt::invariant_orbits::declared_queries::capability::declarations::*;
use worth_query_declaration::facade::application_capability::*;
use worth_query_declaration::facade::application_schema::*;
pub fn declare<S: OrbitModel>(
    schema: ApplicationSchemaDeclarationBuilder<S>,
) -> ApplicationSchemaDeclarationBuilder<S> {
    schema
        .capability_context(QueryContext::reference())
        .capability_provenance(QueryProvenance::reference())
        .operation(
            Inspect::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_read_entity(Inspect::reference(), Node::reference())
        .operation_read_field(
            Inspect::reference(),
            select_field::<OrbitRecords, Node, NodeData, u64, _, _>(
                OrbitRecords,
                Node,
                NodeData,
                "NodeKey",
            ),
        )
        .capability(contract::<S>())
}
pub fn contract<S: OrbitModel>(
) -> ApplicationCapabilityContract<S, ReadOrbit<S>, Inspect, InspectInput> {
    ApplicationCapabilityContractBuilder::new(
        ReadOrbit::reference(),
        Inspect::reference(),
        Grant::reference(),
    )
    .target(ApplicationCapabilityTargetDefinition::new(
        ApplicationCapabilityValueBinding::new(
            select_field::<_, _, _, bool, _, _>(GrantRecords, Grant, GrantFacts, "GrantAction"),
            flag(false),
        )
        .unwrap(),
        ApplicationCapabilityRelationBinding::from_reference(Resource::reference::<S>()),
        ApplicationCapabilityRelationDimension::not_applicable(),
        ApplicationCapabilityFieldDimension::bound(select_field::<_, _, _, u64, _, _>(
            GrantRecords,
            Grant,
            GrantFacts,
            "GrantDisclosure",
        ))
        .unwrap(),
        ApplicationCapabilityValueBinding::new(
            select_field::<_, _, _, bool, _, _>(GrantRecords, Grant, GrantFacts, "GrantPurpose"),
            flag(false),
        )
        .unwrap(),
    ))
    .constraints(ApplicationCapabilityConstraintDefinition::new(
        ApplicationCapabilityMagnitudeDimension::not_applicable(),
        ApplicationCapabilityCardinalityDimension::One,
        ApplicationCapabilityCurrentnessDefinition::new(
            ApplicationCapabilityValueBinding::new(
                select_field::<_, _, _, bool, _, _>(GrantRecords, Grant, GrantFacts, "GrantActive"),
                flag(true),
            )
            .unwrap(),
            ApplicationCapabilityWorkflowDefinition::new(
                ApplicationCapabilityFieldBinding::from_reference(select_field::<
                    _,
                    _,
                    _,
                    bool,
                    _,
                    _,
                >(
                    GrantRecords,
                    Grant,
                    GrantFacts,
                    "GrantWorkflow",
                ))
                .unwrap(),
                ApplicationCapabilityFieldBinding::from_reference(select_field::<
                    OrbitRecords,
                    Node,
                    NodeData,
                    bool,
                    _,
                    _,
                >(
                    OrbitRecords,
                    Node,
                    NodeData,
                    "Marked",
                ))
                .unwrap(),
            ),
            ApplicationCapabilityValidityDefinition::new(
                ApplicationCapabilityValidityTimeline::UnixEpochSeconds,
                ApplicationCapabilityFieldBinding::from_reference(
                    select_field::<_, _, _, u64, _, _>(
                        GrantRecords,
                        Grant,
                        GrantFacts,
                        "GrantFrom",
                    ),
                )
                .unwrap(),
                ApplicationCapabilityFieldBinding::from_reference(
                    select_field::<_, _, _, u64, _, _>(
                        GrantRecords,
                        Grant,
                        GrantFacts,
                        "GrantUntil",
                    ),
                )
                .unwrap(),
            ),
        ),
        QueryContext::<S>::reference(),
    ))
    .delegation(ApplicationCapabilityDelegationDefinition::new(
        ApplicationCapabilityRelationBinding::from_reference(ParentGrant::reference::<S>()),
        ApplicationCapabilityRelationBinding::from_reference(Issuer::reference::<S>()),
        ApplicationCapabilityRelationBinding::from_reference(Holder::reference::<S>()),
        ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, u64, _, _>(
            GrantRecords,
            Grant,
            GrantFacts,
            "GrantLimit",
        ))
        .unwrap(),
        QueryProvenance::<S>::reference(),
    ))
    .composition(ApplicationCapabilityComposition::new(
        ApplicationCapabilityDecisionComposition::new(
            ApplicationCapabilityAllowRule::new(ApplicationCapabilityGraphRule::any(
                [
                    ApplicationCapabilityGraphClause::new(
                        ApplicationAuthorizationPathBuilder::from_principal(
                            Principal::reference::<S>(),
                        )
                        .forward(Holder::reference())
                        .forward(Resource::reference())
                        .allow(Node::reference()),
                    ),
                ],
            )),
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
                            GrantRecords,
                            Grant,
                            GrantFacts,
                            "GrantDisclosure",
                        ),
                        [
                            ApplicationEncodedScalarValue::<U64ApplicationValueBinding>::try_new(0)
                                .unwrap(),
                        ],
                    )
                    .unwrap(),
                ]),
            ]),
        ),
    ))
    .elevation(ApplicationCapabilityElevationRule::not_applicable())
    .build()
}
pub fn flag(value: bool) -> ApplicationEncodedScalarValue<BoolApplicationValueBinding> {
    ApplicationEncodedScalarValue::try_new(value).unwrap()
}
