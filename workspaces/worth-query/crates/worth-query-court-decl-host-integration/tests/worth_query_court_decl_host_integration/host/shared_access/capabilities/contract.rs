use super::*;

pub(crate) fn build_capability_contract<Cap, Op, Dimension>(
    capability: ApplicationCapabilityRef<SharedProjectSchema, Cap>,
    operation: ApplicationOperationRef<SharedProjectSchema, Op, String>,
    field_dimension: Dimension,
    accepted_values: Vec<ApplicationEncodedScalarValue<Dimension::Binding>>,
) -> ApplicationCapabilityContract<SharedProjectSchema, Cap, Op, String>
where
    Dimension: RecordSelection<Entity = ProjectGrant> + Copy + 'static,
    Cap: ApplicationCapabilityMarkerIdentity + 'static,
    Op: ApplicationOperationMarkerIdentity<SharedProjectSchema> + 'static,
    Op::InputBinding: ApplicationStructuredValueBinding<Value = String>,
    String: ApplicationCapabilityRequest<SharedProjectSchema, Cap>,
{
    let allow = ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
        .forward(Grantee::reference())
        .forward(GrantResource::reference())
        .allow(Project::reference());
    ApplicationCapabilityContractBuilder::new(capability, operation, ProjectGrant::reference())
        .target(capability_target(field_dimension))
        .constraints(capability_constraints())
        .delegation(capability_delegation())
        .composition(capability_composition(allow, field_dimension, accepted_values))
        .elevation(ApplicationCapabilityElevationRule::not_applicable())
        .build()
}

fn capability_target<Dimension>(field_dimension: Dimension) -> ApplicationCapabilityTargetDefinition
where
    Dimension: RecordSelection<Entity = ProjectGrant> + Copy + 'static,
{
    ApplicationCapabilityTargetDefinition::new(
        ApplicationCapabilityValueBinding::new(
            select_field::<_, _, _, ScopeGrantAction, _, _>(
                SharedModel,
                ProjectGrant,
                ProjectGrantAspect,
                "GrantAction",
            ),
            scope_grant_value(ScopeGrantAction::Access),
        )
        .unwrap(),
        ApplicationCapabilityRelationBinding::from_reference(GrantResource::reference()),
        ApplicationCapabilityRelationDimension::not_applicable(),
        ApplicationCapabilityFieldDimension::bound(field_dimension).unwrap(),
        ApplicationCapabilityValueBinding::new(
            select_field::<_, _, _, ScopeGrantPurpose, _, _>(
                SharedModel,
                ProjectGrant,
                ProjectGrantAspect,
                "GrantPurpose",
            ),
            scope_grant_value(ScopeGrantPurpose::Shared),
        )
        .unwrap(),
    )
}

fn capability_constraints() -> ApplicationCapabilityConstraintDefinition {
    ApplicationCapabilityConstraintDefinition::new(
        ApplicationCapabilityMagnitudeDimension::not_applicable(),
        ApplicationCapabilityCardinalityDimension::One,
        ApplicationCapabilityCurrentnessDefinition::new(
            ApplicationCapabilityValueBinding::new(
                select_field::<_, _, _, bool, _, _>(SharedModel, ProjectGrant, ProjectGrantAspect, "GrantActive"),
                ApplicationEncodedScalarValue::<BoolApplicationValueBinding>::try_new(true).unwrap(),
            )
            .unwrap(),
            ApplicationCapabilityWorkflowDefinition::new(
                ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, String, _, _>(
                    SharedModel,
                    ProjectGrant,
                    ProjectGrantAspect,
                    "GrantWorkflow",
                ))
                .unwrap(),
                ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, String, _, _>(
                    SharedModel,
                    Project,
                    ProjectStateAspect,
                    "ProjectKey",
                ))
                .unwrap(),
            ),
            ApplicationCapabilityValidityDefinition::new(
                ApplicationCapabilityValidityTimeline::UnixEpochSeconds,
                ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, u64, _, _>(
                    SharedModel,
                    ProjectGrant,
                    ProjectGrantAspect,
                    "GrantNotBefore",
                ))
                .unwrap(),
                ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, u64, _, _>(
                    SharedModel,
                    ProjectGrant,
                    ProjectGrantAspect,
                    "GrantNotAfter",
                ))
                .unwrap(),
            ),
        ),
        SharedAccessContext::reference(),
    )
}

fn capability_delegation() -> ApplicationCapabilityDelegationDefinition {
    ApplicationCapabilityDelegationDefinition::new(
        ApplicationCapabilityRelationBinding::from_reference(GrantParent::reference()),
        ApplicationCapabilityRelationBinding::from_reference(Grantor::reference()),
        ApplicationCapabilityRelationBinding::from_reference(Grantee::reference()),
        ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, u64, _, _>(
            SharedModel,
            ProjectGrant,
            ProjectGrantAspect,
            "GrantDelegationLimit",
        ))
        .unwrap(),
        SharedAccessProvenance::reference(),
    )
}

fn capability_composition<Dimension>(
    allow: ApplicationAuthorizationPath,
    field_dimension: Dimension,
    accepted_values: Vec<ApplicationEncodedScalarValue<Dimension::Binding>>,
) -> ApplicationCapabilityComposition
where
    Dimension: RecordSelection<Entity = ProjectGrant> + Copy + 'static,
{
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
            ApplicationCapabilityRecordedActorRule::not_applicable(),
        ),
        ApplicationCapabilityPropagationComposition::new(
            ApplicationCapabilityDelegationRule::forbidden(),
            ApplicationCapabilityDisclosureRule::permit([ApplicationCapabilityScopeGuard::requiring([
                ApplicationCapabilityAcceptedValues::one_of(field_dimension, accepted_values).unwrap(),
            ])]),
        ),
    )
}
