//! Capability contracts and operation declarations for rooted delegation,
//! revocation, and governed emergency elevation (`Grant -> Folder -> Document`).
use std::time::Duration;

use worth_query_decl::facade::application_capability::*;
use worth_query_decl::facade::application_schema::*;

use super::inputs::*;
use super::schema::*;

fn rooted_resource() -> ApplicationCapabilityResourcePath {
    ApplicationCapabilityResourcePath::root(GrantFolder::reference(), FolderSlot::reference())
        .transitive_forward(
            FolderChild::reference(),
            ApplicationAuthorizationTransitiveDepth::new(2).unwrap(),
        )
        .forward(FolderDoc::reference())
        .finish()
        .expect("rooted folder->doc path is finite")
}

fn rooted_allow() -> ApplicationCapabilityGraphClause {
    let path = ApplicationAuthorizationPathBuilder::from_principal(User::reference())
        .forward(GrantHolder::reference())
        .forward(GrantFolder::reference())
        .transitive_forward(
            FolderChild::reference(),
            ApplicationAuthorizationTransitiveDepth::new(2).unwrap(),
        )
        .forward(FolderDoc::reference())
        .allow(Document::reference());
    ApplicationCapabilityGraphClause::new(path).anchored([
        ApplicationCapabilityPathContextAnchor::after_forward(
            GrantFolder::reference(),
            FolderSlot::reference(),
        ),
    ])
}

fn conflict_clause() -> ApplicationCapabilityGraphRule {
    let path = ApplicationAuthorizationPathBuilder::from_principal(User::reference())
        .forward(ConflictDoc::reference())
        .deny(Document::reference());
    ApplicationCapabilityGraphRule::any([ApplicationCapabilityGraphClause::new(path)])
}

fn rooted_target(action: u64) -> ApplicationCapabilityTargetDefinition {
    ApplicationCapabilityTargetDefinition::new(
        application_capability_grant_value(GrantRow::COL.action, action).unwrap(),
        rooted_resource(),
        ApplicationCapabilityRelationDimension::not_applicable(),
        ApplicationCapabilityFieldDimension::not_applicable(),
        application_capability_grant_value(GrantRow::COL.purpose, PURPOSE_WORK).unwrap(),
    )
}

fn rooted_constraints() -> ApplicationCapabilityConstraintDefinition {
    ApplicationCapabilityConstraintDefinition::new(
        ApplicationCapabilityMagnitudeDimension::not_applicable(),
        ApplicationCapabilityCardinalityDimension::One,
        ApplicationCapabilityCurrentnessDefinition::new(
            application_capability_grant_value(GrantRow::COL.status, STATUS_ACTIVE).unwrap(),
            ApplicationCapabilityWorkflowDefinition::new(
                ApplicationCapabilityFieldBinding::from_reference(GrantRow::COL.grant_workflow)
                    .unwrap(),
                ApplicationCapabilityFieldBinding::from_reference(DocumentRow::COL.workflow_id)
                    .unwrap(),
            ),
            ApplicationCapabilityValidityDefinition::new(
                ApplicationCapabilityValidityTimeline::UnixEpochSeconds,
                ApplicationCapabilityFieldBinding::from_reference(GrantRow::COL.valid_from)
                    .unwrap(),
                ApplicationCapabilityFieldBinding::from_reference(GrantRow::COL.valid_until)
                    .unwrap(),
            ),
        ),
        FolderContext::reference(),
    )
}

fn base_delegation() -> ApplicationCapabilityDelegationDefinition {
    ApplicationCapabilityDelegationDefinition::new(
        ApplicationCapabilityRelationBinding::from_reference(GrantParent::reference()),
        ApplicationCapabilityRelationBinding::from_reference(GrantGrantor::reference()),
        ApplicationCapabilityRelationBinding::from_reference(GrantHolder::reference()),
        ApplicationCapabilityFieldBinding::from_reference(GrantRow::COL.remaining).unwrap(),
        GrantProvenance::reference(),
    )
}

fn command_composition(
    conflict: ApplicationCapabilityConflictRule,
    distinct: ApplicationCapabilityDistinctActorRule,
) -> ApplicationCapabilityComposition {
    ApplicationCapabilityComposition::new(
        ApplicationCapabilityDecisionComposition::new(
            ApplicationCapabilityAllowRule::new(ApplicationCapabilityGraphRule::any([
                rooted_allow(),
            ])),
            ApplicationCapabilityDenyRule::not_applicable(),
            conflict,
        ),
        ApplicationCapabilityActorComposition::new(
            ApplicationCapabilitySeparationOfDutyRule::not_applicable(),
            distinct,
            ApplicationCapabilityRecordedActorRule::not_applicable(),
        ),
        ApplicationCapabilityPropagationComposition::new(
            ApplicationCapabilityDelegationRule::forbidden(),
            ApplicationCapabilityDisclosureRule::not_applicable(),
        ),
    )
}

fn requester_distinct() -> ApplicationCapabilityDistinctActorRule {
    let clause = ApplicationCapabilityGraphClause::new(
        ApplicationAuthorizationPathBuilder::from_principal(User::reference())
            .forward(ElevationRequester::reference())
            .forward(ElevationGrant::reference())
            .forward(GrantFolder::reference())
            .forward(FolderDoc::reference())
            .deny(Document::reference()),
    )
    .anchored([
        ApplicationCapabilityPathContextAnchor::after_forward(
            ElevationRequester::reference(),
            ElevationSlot::reference(),
        ),
        ApplicationCapabilityPathContextAnchor::after_forward(
            GrantFolder::reference(),
            FolderSlot::reference(),
        ),
    ]);
    ApplicationCapabilityDistinctActorRule::when(ApplicationCapabilityGraphRule::any([clause]))
}

fn edit_contract(
) -> ApplicationCapabilityContract<RootedSchema, EditDocCapability, EditDocOp, DocInput> {
    ApplicationCapabilityContractBuilder::new(
        EditDocCapability::reference(),
        EditDocOp::reference(),
        Grant::reference(),
    )
    .target(rooted_target(ACTION_EDIT))
    .constraints(rooted_constraints())
    .delegation(
        base_delegation()
            .with_activation(ApplicationCapabilityDelegationActivationDefinition::new(
                DelegateDocOp::reference(),
                ApplicationCapabilityFieldBinding::from_reference(GrantRow::COL.grant_id).unwrap(),
            ))
            .with_revocation(ApplicationCapabilityRevocationDefinition::new(
                RevokeDocOp::reference(),
                ApplicationCapabilityFieldBinding::from_reference(GrantRow::COL.grant_id).unwrap(),
                application_capability_grant_value(GrantRow::COL.status, STATUS_REVOKED).unwrap(),
            )),
    )
    .composition(ApplicationCapabilityComposition::new(
        ApplicationCapabilityDecisionComposition::new(
            ApplicationCapabilityAllowRule::new(ApplicationCapabilityGraphRule::any([
                rooted_allow(),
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
            ApplicationCapabilityDelegationRule::narrow_all_dimensions(
                ApplicationCapabilityDelegationDepth::new(2).unwrap(),
            ),
            ApplicationCapabilityDisclosureRule::not_applicable(),
        ),
    ))
    .elevation(ApplicationCapabilityElevationRule::not_applicable())
    .build()
}

fn emerg_contract(
) -> ApplicationCapabilityContract<RootedSchema, EmergDocCapability, EmergDocOp, DocInput> {
    let elev_def = ApplicationCapabilityElevationDefinition::new(
        ApplicationCapabilityFieldBinding::from_reference(ElevationRow::COL.elevation_id).unwrap(),
        ApplicationCapabilityFieldBinding::from_reference(ElevationRow::COL.reason).unwrap(),
        ApplicationCapabilityFieldBinding::from_reference(ElevationRow::COL.elev_status).unwrap(),
        ApplicationCapabilityFieldBinding::from_reference(ElevationRow::COL.closed_at).unwrap(),
        ApplicationCapabilityElevationStates::new(
            application_capability_grant_value(ElevationRow::COL.elev_status, ELEV_REQUESTED)
                .unwrap(),
            application_capability_grant_value(ElevationRow::COL.elev_status, ELEV_APPROVED)
                .unwrap(),
            application_capability_grant_value(ElevationRow::COL.elev_status, ELEV_EXPIRED)
                .unwrap(),
            application_capability_grant_value(ElevationRow::COL.elev_status, ELEV_REVOKED)
                .unwrap(),
        ),
        ApplicationCapabilityValidityDefinition::new(
            ApplicationCapabilityValidityTimeline::UnixEpochSeconds,
            ApplicationCapabilityFieldBinding::from_reference(ElevationRow::COL.not_before)
                .unwrap(),
            ApplicationCapabilityFieldBinding::from_reference(ElevationRow::COL.not_after).unwrap(),
        ),
        Duration::from_secs(600),
        ApplicationCapabilityRelationBinding::from_reference(ElevationRequester::reference()),
        ApplicationCapabilityRelationBinding::from_reference(ElevationApprover::reference()),
        ApplicationCapabilityRelationBinding::from_reference(ElevationGrant::reference()),
        ApplicationCapabilityElevationLifecycleDefinition::new(
            ApplicationCapabilityContextEntitySlotBinding::from_reference(
                ElevationSlot::reference(),
            ),
            ApplicationCapabilityContextEntitySlotBinding::from_reference(ReviewSlot::reference()),
            ApplicationCapabilityTransitionBinding::from_references(
                ReqElevCapability::reference(),
                ReqElevOp::reference(),
            ),
            ApplicationCapabilityTransitionBinding::from_references(
                ApproveElevCapability::reference(),
                ApproveElevOp::reference(),
            ),
            ApplicationCapabilityTransitionBinding::from_references(
                RevokeElevCapability::reference(),
                RevokeElevOp::reference(),
            ),
            ApplicationCapabilityTransitionBinding::from_references(
                CompleteReviewCapability::reference(),
                CompleteReviewOp::reference(),
            ),
        ),
        ApplicationCapabilityMandatoryReviewDefinition::new(
            ApplicationCapabilityRelationBinding::from_reference(ElevationReview::reference()),
            ApplicationCapabilityFieldBinding::from_reference(ReviewRow::COL.review_id).unwrap(),
            application_capability_grant_value(ReviewRow::COL.review_kind, REVIEW_KIND_ELEV)
                .unwrap(),
            ApplicationCapabilityRelationBinding::from_reference(ReviewDoc::reference()),
            ApplicationCapabilityRelationBinding::from_reference(Reviewer::reference()),
            ApplicationCapabilityFieldBinding::from_reference(ReviewRow::COL.review_status)
                .unwrap(),
            ApplicationCapabilityFieldBinding::from_reference(ReviewRow::COL.reviewed_at).unwrap(),
            application_capability_grant_value(ReviewRow::COL.review_status, REVIEW_REQUIRED)
                .unwrap(),
            application_capability_grant_value(ReviewRow::COL.review_status, REVIEW_COMPLETED)
                .unwrap(),
        ),
    )
    .with_resource_relation(ApplicationCapabilityRelationBinding::from_reference(
        ElevationDoc::reference(),
    ));

    ApplicationCapabilityContractBuilder::new(
        EmergDocCapability::reference(),
        EmergDocOp::reference(),
        Grant::reference(),
    )
    .target(rooted_target(ACTION_EMERG))
    .constraints(rooted_constraints())
    .delegation(base_delegation())
    .composition(command_composition(
        ApplicationCapabilityConflictRule::when(conflict_clause()),
        ApplicationCapabilityDistinctActorRule::not_applicable(),
    ))
    .elevation(ApplicationCapabilityElevationRule::governed(elev_def))
    .build()
}

fn simple_cmd<Cap, Op, In>(
    cap: ApplicationCapabilityRef<RootedSchema, Cap>,
    op: ApplicationOperationRef<RootedSchema, Op, In>,
    action: u64,
    conflict: ApplicationCapabilityConflictRule,
    distinct: ApplicationCapabilityDistinctActorRule,
) -> ApplicationCapabilityContract<RootedSchema, Cap, Op, In>
where
    Op: ApplicationOperationMarkerIdentity<RootedSchema>,
    Op::InputBinding: ApplicationStructuredValueBinding<Value = In>,
{
    ApplicationCapabilityContractBuilder::new(cap, op, Grant::reference())
        .target(rooted_target(action))
        .constraints(rooted_constraints())
        .delegation(base_delegation())
        .composition(command_composition(conflict, distinct))
        .elevation(ApplicationCapabilityElevationRule::not_applicable())
        .build()
}

pub fn declare(
    s: ApplicationSchemaDeclarationBuilder<RootedSchema>,
) -> ApplicationSchemaDeclarationBuilder<RootedSchema> {
    let s = s
        .capability_context(FolderContext::reference())
        .capability_context_entity_slot(FolderSlot::reference())
        .capability_context_entity_slot(ElevationSlot::reference())
        .capability_context_entity_slot(ReviewSlot::reference())
        .capability_provenance(GrantProvenance::reference())
        .operation(
            EditDocOp::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(EditDocOp::reference(), 64)
        .operation_read_field(EditDocOp::reference(), DocumentRow::COL.doc_id)
        .operation_read_field(EditDocOp::reference(), FolderRow::COL.folder_id)
        .operation(
            DelegateDocOp::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(DelegateDocOp::reference(), 64)
        .operation_read_field(DelegateDocOp::reference(), DocumentRow::COL.doc_id)
        .operation_read_field(DelegateDocOp::reference(), FolderRow::COL.folder_id)
        .operation_read_field(DelegateDocOp::reference(), GrantRow::COL.grant_id)
        .operation_read_field(DelegateDocOp::reference(), UserRow::COL.user_id)
        .operation(
            RevokeDocOp::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(RevokeDocOp::reference(), 64)
        .operation(
            EmergDocOp::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(EmergDocOp::reference(), 64)
        .operation_read_field(EmergDocOp::reference(), DocumentRow::COL.doc_id)
        .operation_read_field(EmergDocOp::reference(), FolderRow::COL.folder_id);
    let s = super::elevation_ops::declare_elev_ops(s);
    s.capability(edit_contract())
        .capability(simple_cmd(
            DelegateDocCapability::reference(),
            DelegateDocOp::reference(),
            ACTION_DELEGATE,
            ApplicationCapabilityConflictRule::not_applicable(),
            ApplicationCapabilityDistinctActorRule::not_applicable(),
        ))
        .capability(
            ApplicationCapabilityContractBuilder::new(
                RevokeDocCapability::reference(),
                RevokeDocOp::reference(),
                Grant::reference(),
            )
            .target(rooted_target(ACTION_REVOKE))
            .constraints(rooted_constraints())
            .delegation(
                base_delegation().with_revocation(ApplicationCapabilityRevocationDefinition::new(
                    RevokeDocOp::reference(),
                    ApplicationCapabilityFieldBinding::from_reference(GrantRow::COL.grant_id)
                        .unwrap(),
                    application_capability_grant_value(GrantRow::COL.status, STATUS_REVOKED)
                        .unwrap(),
                )),
            )
            .composition(command_composition(
                ApplicationCapabilityConflictRule::not_applicable(),
                ApplicationCapabilityDistinctActorRule::not_applicable(),
            ))
            .elevation(ApplicationCapabilityElevationRule::not_applicable())
            .build(),
        )
        .capability(emerg_contract())
        .capability(simple_cmd(
            ReqElevCapability::reference(),
            ReqElevOp::reference(),
            ACTION_REQ_ELEV,
            ApplicationCapabilityConflictRule::not_applicable(),
            ApplicationCapabilityDistinctActorRule::not_applicable(),
        ))
        .capability(simple_cmd(
            ApproveElevCapability::reference(),
            ApproveElevOp::reference(),
            ACTION_APPROVE_ELEV,
            ApplicationCapabilityConflictRule::when(conflict_clause()),
            requester_distinct(),
        ))
        .capability(simple_cmd(
            RevokeElevCapability::reference(),
            RevokeElevOp::reference(),
            ACTION_CLOSE_ELEV,
            ApplicationCapabilityConflictRule::when(conflict_clause()),
            requester_distinct(),
        ))
        .capability(simple_cmd(
            CompleteReviewCapability::reference(),
            CompleteReviewOp::reference(),
            ACTION_COMPLETE_REVIEW,
            ApplicationCapabilityConflictRule::when(conflict_clause()),
            requester_distinct(),
        ))
}
