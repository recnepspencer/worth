//! Installs the deployment grant model and its existing Query capability policy.
use super::capability::encoded;
use super::*;
use crate::schema::{
    DeploymentRecords, ProgramDeploymentGrant, ProgramDeploymentGrantFacts, ProgramDeploymentScope,
    ProgramDeploymentScopeFacts,
};
use worth_query_decl::facade::application_capability::*;
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
pub(crate) fn install(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    let schema = schema
        .capability_context(ProgramDeploymentContext::reference())
        .capability_provenance(ProgramDeploymentProvenance::reference())
        .operation(
            DeployBankProgramOperation::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(DeployBankProgramOperation::reference(), 512)
        .operation_read_field(
            DeployBankProgramOperation::reference(),
            select_field::<
                _,
                _,
                _,
                <ProgramDeploymentSourceRevision as RecordSelection>::Value,
                _,
                _,
            >(
                DeploymentRecords,
                ProgramDeploymentScope,
                ProgramDeploymentScopeFacts,
                "ProgramDeploymentSourceRevision",
            ),
        )
        .capability(contract());
    super::revocation::install(schema)
}
fn contract() -> ApplicationCapabilityContract<
    BankSchema,
    DeployBankProgram,
    DeployBankProgramOperation,
    ProgramDeploymentInput,
> {
    let path = ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
        .forward(ProgramDeploymentGrantGrantee::reference())
        .forward(ProgramDeploymentGrantResource::reference())
        .allow(ProgramDeploymentScope::reference());
    ApplicationCapabilityContractBuilder::new(
        DeployBankProgram::reference(),
        DeployBankProgramOperation::reference(),
        ProgramDeploymentGrant::reference(),
    )
    .target(ApplicationCapabilityTargetDefinition::new(
        ApplicationCapabilityValueBinding::new(
            select_field::<_, _, _, <ProgramDeploymentGrantAction as RecordSelection>::Value, _, _>(DeploymentRecords, ProgramDeploymentGrant, ProgramDeploymentGrantFacts, "ProgramDeploymentGrantAction"),
            encoded("deploy-bank-program".to_owned()),
        ).unwrap(),
        ApplicationCapabilityRelationBinding::from_reference(
            ProgramDeploymentGrantResource::reference(),
        ),
        ApplicationCapabilityRelationDimension::not_applicable(),
        ApplicationCapabilityFieldDimension::not_applicable(),
        ApplicationCapabilityValueBinding::new(
            select_field::<_, _, _, <ProgramDeploymentGrantPurpose as RecordSelection>::Value, _, _>(DeploymentRecords, ProgramDeploymentGrant, ProgramDeploymentGrantFacts, "ProgramDeploymentGrantPurpose"),
            encoded("program-deployment".to_owned()),
        ).unwrap(),
    ))
    .constraints(ApplicationCapabilityConstraintDefinition::new(
        ApplicationCapabilityMagnitudeDimension::not_applicable(),
        ApplicationCapabilityCardinalityDimension::One,
        ApplicationCapabilityCurrentnessDefinition::new(
            ApplicationCapabilityValueBinding::new(
                select_field::<_, _, _, <ProgramDeploymentGrantStatus as RecordSelection>::Value, _, _>(DeploymentRecords, ProgramDeploymentGrant, ProgramDeploymentGrantFacts, "ProgramDeploymentGrantStatus"),
                encoded("active".to_owned()),
            ).unwrap(),
            ApplicationCapabilityWorkflowDefinition::new(
                ApplicationCapabilityFieldBinding::from_reference(
                    select_field::<_, _, _, <ProgramDeploymentGrantSourceRevision as RecordSelection>::Value, _, _>(DeploymentRecords, ProgramDeploymentGrant, ProgramDeploymentGrantFacts, "ProgramDeploymentGrantSourceRevision"),
                ).unwrap(),
                ApplicationCapabilityFieldBinding::from_reference(
                    select_field::<_, _, _, <ProgramDeploymentSourceRevision as RecordSelection>::Value, _, _>(DeploymentRecords, ProgramDeploymentScope, ProgramDeploymentScopeFacts, "ProgramDeploymentSourceRevision"),
                ).unwrap(),
            ),
            ApplicationCapabilityValidityDefinition::new(
                ApplicationCapabilityValidityTimeline::UnixEpochSeconds,
                ApplicationCapabilityFieldBinding::from_reference(
                    select_field::<_, _, _, <ProgramDeploymentGrantNotBefore as RecordSelection>::Value, _, _>(DeploymentRecords, ProgramDeploymentGrant, ProgramDeploymentGrantFacts, "ProgramDeploymentGrantNotBefore"),
                ).unwrap(),
                ApplicationCapabilityFieldBinding::from_reference(
                    select_field::<_, _, _, <ProgramDeploymentGrantNotAfter as RecordSelection>::Value, _, _>(DeploymentRecords, ProgramDeploymentGrant, ProgramDeploymentGrantFacts, "ProgramDeploymentGrantNotAfter"),
                ).unwrap(),
            ),
        ),
        ProgramDeploymentContext::reference(),
    ))
    .delegation(ApplicationCapabilityDelegationDefinition::new(
        ApplicationCapabilityRelationBinding::from_reference(
            ProgramDeploymentGrantParent::reference(),
        ),
        ApplicationCapabilityRelationBinding::from_reference(
            ProgramDeploymentGrantGrantor::reference(),
        ),
        ApplicationCapabilityRelationBinding::from_reference(
            ProgramDeploymentGrantGrantee::reference(),
        ),
        ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, <ProgramDeploymentGrantDepth as RecordSelection>::Value, _, _>(DeploymentRecords, ProgramDeploymentGrant, ProgramDeploymentGrantFacts, "ProgramDeploymentGrantDepth")).unwrap(),
        ProgramDeploymentProvenance::reference(),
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
            ApplicationCapabilityDistinctActorRule::not_applicable(), worth_query_decl::facade::application_capability::ApplicationCapabilityRecordedActorRule::not_applicable()),
        ApplicationCapabilityPropagationComposition::new(
            ApplicationCapabilityDelegationRule::forbidden(),
            ApplicationCapabilityDisclosureRule::not_applicable(),
        ),
    ))
    .elevation(ApplicationCapabilityElevationRule::not_applicable())
    .build()
}
