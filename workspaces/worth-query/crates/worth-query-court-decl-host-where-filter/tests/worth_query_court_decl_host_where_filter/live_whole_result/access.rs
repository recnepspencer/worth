//! Capability, ability, and policy declarations for governed whole-result live
//! subscriptions (`GrantStatus = 1` active, `GrantStatus = 2` revoked).
use super::schema::*;
use worth_query_decl::facade::application_capability::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::Registration;
use worth_query_decl::facade::application_schema::{
    ApplicationAuthorizationPathBuilder, ApplicationEncodedScalarValue,
    ApplicationSchemaDeclarationBuilder, ApplicationSchemaDeclarationDenial,
    OperationRequiresAbility, StringApplicationValueBinding, U64ApplicationValueBinding,
};
use worth_query_decl::facade::*;

worth_query_capability!(pub ReadBoard in Schema, identity "live-whole-result.cap.v1");
worth_query_capability_context!(pub BoardCtx in Schema);
worth_query_capability_provenance!(pub BoardProv in Schema);
worth_query_ability!(pub ReadBoardRows scoped_to Project, in Schema);
worth_query_policy!(pub BoardReadPolicy in Schema);
worth_query_ability!(pub EditBoard scoped_to Project, in Schema);
worth_query_policy!(pub BoardEditPolicy in Schema);
impl OperationRequiresAbility<super::mutations::MutateLiveBoardOp> for EditBoard {}

#[derive(Clone, Debug, worth_foundational::facade::WorthValue)]
pub struct ReadBoardAccess {
    pub project: String,
}
worth_query_structured_value_binding!(pub AccessInput for ReadBoardAccess { identity: "live-whole-result.access.v1" });
worth_query_operation!(pub InspectBoard for Schema, input AccessInput);
worth_query_operation_reads!(InspectBoard => [ProjectKey, GrantDisclosure]);

pub fn tag(v: u64) -> ApplicationEncodedScalarValue<U64ApplicationValueBinding> {
    ApplicationEncodedScalarValue::try_new(v).unwrap()
}

impl ApplicationCapabilityRequest<Schema, ReadBoard> for ReadBoardAccess {
    type Scope = Project;
    type Context = BoardCtx;
    fn capability_request(
        &self,
    ) -> Result<
        ApplicationCapabilityRequestProjection<Schema, Project, BoardCtx>,
        ApplicationCapabilityRequestProjectionDenial,
    > {
        Ok(ApplicationCapabilityRequestProjection::new(
            ApplicationCapabilityEntitySelector::new(
                select_field::<_, _, _, String, _, _>(Board, Project, ProjectFacts, "ProjectKey"),
                ApplicationEncodedScalarValue::<StringApplicationValueBinding>::try_new(
                    self.project.clone(),
                )
                .unwrap(),
            )
            .unwrap(),
            tag(1),
            tag(1),
            ApplicationCapabilityRequestContext::new(BoardCtx::reference()),
        )
        .field(tag(1)))
    }
}

pub struct AccessRegistration;
impl Registration<Schema> for AccessRegistration {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<Schema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<Schema>, ApplicationSchemaDeclarationDenial>
    {
        let path = ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
            .forward(GrantGrantee::reference())
            .forward(GrantResource::reference())
            .allow(Project::reference());
        let cap = ApplicationCapabilityContractBuilder::new(
            ReadBoard::reference(),
            InspectBoard::reference(),
            BoardGrant::reference(),
        )
        .target(ApplicationCapabilityTargetDefinition::new(
            ApplicationCapabilityValueBinding::new(
                select_field::<_, _, _, u64, _, _>(
                    Board,
                    BoardGrant,
                    BoardGrantFacts,
                    "GrantAction",
                ),
                tag(1),
            )
            .unwrap(),
            ApplicationCapabilityRelationBinding::from_reference(GrantResource::reference()),
            ApplicationCapabilityRelationDimension::not_applicable(),
            ApplicationCapabilityFieldDimension::bound(select_field::<_, _, _, u64, _, _>(
                Board,
                BoardGrant,
                BoardGrantFacts,
                "GrantDisclosure",
            ))
            .unwrap(),
            ApplicationCapabilityValueBinding::new(
                select_field::<_, _, _, u64, _, _>(
                    Board,
                    BoardGrant,
                    BoardGrantFacts,
                    "GrantPurpose",
                ),
                tag(1),
            )
            .unwrap(),
        ))
        .constraints(ApplicationCapabilityConstraintDefinition::new(
            ApplicationCapabilityMagnitudeDimension::not_applicable(),
            ApplicationCapabilityCardinalityDimension::One,
            ApplicationCapabilityCurrentnessDefinition::new(
                ApplicationCapabilityValueBinding::new(
                    select_field::<_, _, _, u64, _, _>(
                        Board,
                        BoardGrant,
                        BoardGrantFacts,
                        "GrantStatus",
                    ),
                    tag(1),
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
                        Board,
                        BoardGrant,
                        BoardGrantFacts,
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
                        Board,
                        Project,
                        ProjectFacts,
                        "ProjectKey",
                    ))
                    .unwrap(),
                ),
                ApplicationCapabilityValidityDefinition::new(
                    ApplicationCapabilityValidityTimeline::UnixEpochSeconds,
                    ApplicationCapabilityFieldBinding::from_reference(select_field::<
                        _,
                        _,
                        _,
                        u64,
                        _,
                        _,
                    >(
                        Board,
                        BoardGrant,
                        BoardGrantFacts,
                        "GrantNotBefore",
                    ))
                    .unwrap(),
                    ApplicationCapabilityFieldBinding::from_reference(select_field::<
                        _,
                        _,
                        _,
                        u64,
                        _,
                        _,
                    >(
                        Board,
                        BoardGrant,
                        BoardGrantFacts,
                        "GrantNotAfter",
                    ))
                    .unwrap(),
                ),
            ),
            BoardCtx::reference(),
        ))
        .delegation(ApplicationCapabilityDelegationDefinition::new(
            ApplicationCapabilityRelationBinding::from_reference(GrantParent::reference()),
            ApplicationCapabilityRelationBinding::from_reference(GrantGrantor::reference()),
            ApplicationCapabilityRelationBinding::from_reference(GrantGrantee::reference()),
            ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, u64, _, _>(
                Board,
                BoardGrant,
                BoardGrantFacts,
                "GrantDepth",
            ))
            .unwrap(),
            BoardProv::reference(),
        ))
        .composition(ApplicationCapabilityComposition::new(
            ApplicationCapabilityDecisionComposition::new(
                ApplicationCapabilityAllowRule::new(ApplicationCapabilityGraphRule::any([
                    ApplicationCapabilityGraphClause::new(path.clone()),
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
                                Board,
                                BoardGrant,
                                BoardGrantFacts,
                                "GrantDisclosure",
                            ),
                            [tag(1)],
                        )
                        .unwrap(),
                    ]),
                ]),
            ),
        ))
        .elevation(ApplicationCapabilityElevationRule::not_applicable())
        .build();
        let edit = ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
            .forward(GrantGrantor::reference())
            .forward(GrantResource::reference())
            .allow(Project::reference());
        Ok(builder
            .policy(BoardEditPolicy::reference())
            .ability(EditBoard::reference())
            .ability_policy(EditBoard::reference(), BoardEditPolicy::reference(), [edit])
            .operation_requires_ability(
                super::mutations::MutateLiveBoardOp::reference(),
                EditBoard::reference(),
            )
            .capability_context(BoardCtx::reference())
            .capability_provenance(BoardProv::reference())
            .ability(ReadBoardRows::reference())
            .policy(BoardReadPolicy::reference())
            .ability_policy(
                ReadBoardRows::reference(),
                BoardReadPolicy::reference(),
                [path],
            )
            .operation(
                InspectBoard::reference()
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .operation_projection_work_budget(InspectBoard::reference(), 32)
            .operation_read_field(
                InspectBoard::reference(),
                select_field::<_, _, _, String, _, _>(Board, Project, ProjectFacts, "ProjectKey"),
            )
            .capability(cap))
    }
}
