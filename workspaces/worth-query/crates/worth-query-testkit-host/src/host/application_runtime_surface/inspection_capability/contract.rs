//! Complete ordinary capability contract; no implicit diagnostic grant.
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::{
    fragment::Registration, ApplicationSchemaDeclarationDenial,
};
use worth_query_decl::facade::application_schema::{
    ApplicationAuthorizationPathBuilder, ApplicationSchemaDeclarationBuilder,
};
impl Registration<HostIdentitySchema> for InspectionContext {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<HostIdentitySchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<HostIdentitySchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(schema.capability_context(Self::reference()))
    }
}
impl Registration<HostIdentitySchema> for InspectionProvenance {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<HostIdentitySchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<HostIdentitySchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(schema.capability_provenance(Self::reference()))
    }
}
impl Registration<HostIdentitySchema> for InspectAccountOperation {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<HostIdentitySchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<HostIdentitySchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(schema
            .operation(
                Self::reference()
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .operation_projection_work_budget(Self::reference(), 32)
            .operation_read_field(Self::reference(), select_field::<_, _, _, String, _, _>(IdentityModel, Account, crate::facade::host::application_runtime_surface::storage_model::AccountIdentity, "AccountNumber")))
    }
}
impl Registration<HostIdentitySchema> for InspectAccountCapability {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<HostIdentitySchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<HostIdentitySchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(schema.capability(definition()))
    }
}
fn definition() -> ApplicationCapabilityContract<
    HostIdentitySchema,
    InspectAccountCapability,
    InspectAccountOperation,
    String,
> {
    let allow = ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
        .forward(Grantor::reference())
        .forward(GrantResource::reference())
        .allow(Account::reference());
    ApplicationCapabilityContractBuilder::new(
        InspectAccountCapability::reference(),
        InspectAccountOperation::reference(),
        InspectionGrant::reference(),
    )
    .target(ApplicationCapabilityTargetDefinition::new(
        ApplicationCapabilityValueBinding::new(select_field::<_, _, _, String, _, _>(InspectionGrants, InspectionGrant, InspectionGrantFacts, "GrantAction"), text("inspect"))
            .unwrap(),
        ApplicationCapabilityRelationBinding::from_reference(GrantResource::reference()),
        ApplicationCapabilityRelationDimension::not_applicable(),
        ApplicationCapabilityFieldDimension::bound(select_field::<_, _, _, String, _, _>(InspectionGrants, InspectionGrant, InspectionGrantFacts, "GrantDisclosure")).unwrap(),
        ApplicationCapabilityValueBinding::new(select_field::<_, _, _, String, _, _>(InspectionGrants, InspectionGrant, InspectionGrantFacts, "GrantPurpose"), text("audit"))
            .unwrap(),
    ))
    .constraints(ApplicationCapabilityConstraintDefinition::new(
        ApplicationCapabilityMagnitudeDimension::not_applicable(),
        ApplicationCapabilityCardinalityDimension::One,
        ApplicationCapabilityCurrentnessDefinition::new(
            ApplicationCapabilityValueBinding::new(
                select_field::<_, _, _, bool, _, _>(InspectionGrants, InspectionGrant, InspectionGrantFacts, "GrantActive"),
                ApplicationEncodedScalarValue::<BoolApplicationValueBinding>::try_new(true)
                    .unwrap(),
            )
            .unwrap(),
            ApplicationCapabilityWorkflowDefinition::new(
                ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, String, _, _>(InspectionGrants, InspectionGrant, InspectionGrantFacts, "GrantWorkflow"))
                .unwrap(),
                ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, String, _, _>(IdentityModel, Account, crate::facade::host::application_runtime_surface::storage_model::AccountIdentity, "AccountNumber"))
                .unwrap(),
            ),
            ApplicationCapabilityValidityDefinition::new(
                ApplicationCapabilityValidityTimeline::UnixEpochSeconds,
                ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, u64, _, _>(InspectionGrants, InspectionGrant, InspectionGrantFacts, "GrantNotBefore"))
                .unwrap(),
                ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, u64, _, _>(InspectionGrants, InspectionGrant, InspectionGrantFacts, "GrantNotAfter"))
                .unwrap(),
            ),
        ),
        InspectionContext::reference(),
    ))
    .delegation(ApplicationCapabilityDelegationDefinition::new(
        ApplicationCapabilityRelationBinding::from_reference(GrantParent::reference()),
        ApplicationCapabilityRelationBinding::from_reference(Grantor::reference()),
        ApplicationCapabilityRelationBinding::from_reference(Grantee::reference()),
        ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, u64, _, _>(InspectionGrants, InspectionGrant, InspectionGrantFacts, "GrantDelegationLimit"))
        .unwrap(),
        InspectionProvenance::reference(),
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
                        select_field::<_, _, _, String, _, _>(InspectionGrants, InspectionGrant, InspectionGrantFacts, "GrantDisclosure"),
                        [text("number")],
                    )
                    .unwrap(),
                ]),
            ]),
        ),
    ))
    .elevation(ApplicationCapabilityElevationRule::not_applicable())
    .build()
}
