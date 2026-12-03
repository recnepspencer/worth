//! The seeded Daymark owner administers projects, tasks and the watcher's mapping.
use worth_query_decl::facade::application_schema::{fragment::*, *};

use super::{actions::*, body_links::*, rename_task::*, schema::*};

pub(super) const OWNER_PRINCIPAL_IDENTITY: u64 = 1;

pub struct DaymarkOwnerAuthorization;
pub(super) struct AdministerDaymark;
struct DaymarkOwnerPolicy;

impl OperationRequiresAbility<DisableMappingOperation> for AdministerDaymark {}
impl OperationRequiresAbility<ExhaustedKeyTaskStateOperation> for AdministerDaymark {}
impl OperationRequiresAbility<NewProjectOperation> for AdministerDaymark {}
impl OperationRequiresAbility<ProbeOccupiedTaskStateOperation> for AdministerDaymark {}
impl OperationRequiresAbility<RenameProjectOperation> for AdministerDaymark {}
impl OperationRequiresAbility<RenameTaskOperation> for AdministerDaymark {}
impl OperationRequiresAbility<RescheduleTaskOperation> for AdministerDaymark {}
impl OperationRequiresAbility<SetDependencyOperation> for AdministerDaymark {}
impl OperationRequiresAbility<SetTaskStateOperation> for AdministerDaymark {}

impl Registration<DaymarkSchema> for DaymarkOwnerAuthorization {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<DaymarkSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<DaymarkSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        let principal: ApplicationEntityRef<DaymarkSchema, Principal> =
            entity(DaymarkFragment, Principal);
        let owner = ApplicationAuthorizationPathBuilder::from_principal(principal)
            .where_equal(
                PrincipalFactsValue::select_principal_id(),
                ApplicationEncodedScalarValue::<U64ApplicationValueBinding>::try_new(
                    OWNER_PRINCIPAL_IDENTITY,
                )
                .expect("native Daymark owner identity"),
            )
            .expect("Daymark owner policy is well-typed")
            .allow(principal);
        let ability =
            ApplicationAbilityRef::<_, AdministerDaymark, Principal>::from_schema_identifiers(
                "AdministerDaymark",
                "Principal",
            );
        let policy = ApplicationPolicyRef::<_, DaymarkOwnerPolicy>::from_schema_identifier(
            "DaymarkOwnerPolicy",
        );

        Ok(builder
            .policy(policy)
            .ability(ability)
            .ability_policy(ability, policy, [owner])
            .operation_requires_ability(DisableMappingOperation::reference(), ability)
            .operation_requires_ability(ExhaustedKeyTaskStateOperation::reference(), ability)
            .operation_requires_ability(NewProjectOperation::reference(), ability)
            .operation_requires_ability(ProbeOccupiedTaskStateOperation::reference(), ability)
            .operation_requires_ability(RenameProjectOperation::reference(), ability)
            .operation_requires_ability(RenameTaskOperation::reference(), ability)
            .operation_requires_ability(RescheduleTaskOperation::reference(), ability)
            .operation_requires_ability(SetDependencyOperation::reference(), ability)
            .operation_requires_ability(SetTaskStateOperation::reference(), ability))
    }
}

pub(super) fn governs() -> worth_query_host::facade::eligibility::WorthQueryEligibilityQuestion<
    DaymarkSchema,
    DaymarkContext,
    AdministerDaymark,
    impl RecordSelection<Entity = Principal, Value = u64> + Send + Sync,
> {
    governs_scope(OWNER_PRINCIPAL_IDENTITY)
}

pub(super) fn governs_scope(
    scope: u64,
) -> worth_query_host::facade::eligibility::WorthQueryEligibilityQuestion<
    DaymarkSchema,
    DaymarkContext,
    AdministerDaymark,
    impl RecordSelection<Entity = Principal, Value = u64> + Send + Sync,
> {
    worth_query_host::facade::eligibility::WorthQueryEligibilityQuestion::new(
        DaymarkContext,
        ApplicationAbilityRef::from_schema_identifiers("AdministerDaymark", "Principal"),
        PrincipalFactsValue::select_principal_id(),
        scope,
    )
}
