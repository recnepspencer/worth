use crate::domain_computation::primary_graph::tests::fixture::*;
use worth_query_declaration::facade::application_schema::fragment::select_field;

pub fn install(
    schema: worth_query_declaration::facade::application_schema::ApplicationSchemaDeclarationBuilder<
        IdentityExecutionSchema,
    >,
) -> worth_query_declaration::facade::application_schema::ApplicationSchemaDeclarationBuilder<
    IdentityExecutionSchema,
> {
    crate::domain_computation::primary_graph::tests::fixture::retained_output_capacity::declare(crate::domain_computation::primary_graph::tests::fixture::own_write_computation::declare(schema))
        .operation(
            ProgramRequiredOperation::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )

        .operation_projection_work_budget(ProgramRequiredOperation::reference(), 8)
        .operation_requires_ability(
            ProgramRequiredOperation::reference(),
            ViewAccount::reference(),
        )
        .operation_write(
            ProgramRequiredOperation::reference(),
            select_field::<_, _, _, String, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountStatus"),
        )
        .operation_read_field(
            ProgramRequiredOperation::reference(),
            select_field::<_, _, _, String, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountStatus"),
        )
        .operation(
            TouchAccountOperation::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )

        .operation_projection_work_budget(TouchAccountOperation::reference(), 32)
        .operation_read_entity(TouchAccountOperation::reference(), Account::reference())
        .operation_requires_ability(TouchAccountOperation::reference(), ViewAccount::reference())
        .operation_write(
            TouchAccountOperation::reference(),
            select_field::<_, _, _, String, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountStatus"),
        )
        .operation_write(
            TouchAccountOperation::reference(),
            select_field::<_, _, _, String, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountLabel"),
        )
        .operation_delete(TouchAccountOperation::reference(), Account::reference())
        .operation_emit(
            TouchAccountOperation::reference(),
            AccountActivityEffect::reference(),
        )
        .operation_emit(
            TouchAccountOperation::reference(),
            LiveActivityEffect::reference(),
        )
        .operation_read_field(
            TouchAccountOperation::reference(),
            select_field::<_, _, _, String, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountStatus"),
        )
        .operation_read_field(
            TouchAccountOperation::reference(),
            select_field::<_, _, _, String, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountLabel"),
        )
        .operation_expected_fact(
            TouchAccountOperation::reference(),
            select_field::<_, _, _, String, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountStatus"),
        )
        .operation(
            PatchAccountDraftOperation::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )

        .operation_projection_work_budget(PatchAccountDraftOperation::reference(), 16)
        .operation_requires_ability(
            PatchAccountDraftOperation::reference(),
            ViewAccount::reference(),
        )
        .operation_write(
            PatchAccountDraftOperation::reference(),
            select_field::<_, _, _, String, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountNote"),
        )
        .operation_write(
            PatchAccountDraftOperation::reference(),
            select_field::<_, _, _, u64, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountScore"),
        )
        .operation_read_field(
            PatchAccountDraftOperation::reference(),
            select_field::<_, _, _, String, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountNote"),
        )
        .operation_read_field(
            PatchAccountDraftOperation::reference(),
            select_field::<_, _, _, u64, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountScore"),
        )
        .operation(
            WrongFieldRetentionOperation::reference()
                .definition()
                .no_external_effect()
                .aftermath(crate::domain_computation::primary_graph::tests::fixture::schema_types::wrong_field_retention::aftermath())
                .finish(),
        )

        .operation_projection_work_budget(WrongFieldRetentionOperation::reference(), 16)
        .operation_requires_ability(
            WrongFieldRetentionOperation::reference(),
            ViewAccount::reference(),
        )
        .operation_write(
            WrongFieldRetentionOperation::reference(),
            select_field::<_, _, _, String, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountLabel"),
        )
        .operation_read_field(
            WrongFieldRetentionOperation::reference(),
            select_field::<_, _, _, String, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountStatus"),
        )
        .operation_read_field(
            WrongFieldRetentionOperation::reference(),
            select_field::<_, _, _, String, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountLabel"),
        )
        .operation(
            ExactStatusRetentionOperation::reference()
                .definition()
                .external_effect(
                    RetainedStatusEffect::reference(),
                    worth_query_installation::facade::WorthQueryExternalEffectCorrelationFamily::new(
                        "test-status-retention-rail",
                    )
                    .unwrap(),
                )
                .aftermath(crate::domain_computation::primary_graph::tests::fixture::schema_types::exact_preimage_retention::status_with_external_owner())
                .finish(),
        )

        .operation_projection_work_budget(ExactStatusRetentionOperation::reference(), 32)
        .operation_requires_ability(
            ExactStatusRetentionOperation::reference(),
            ViewAccount::reference(),
        )
        .operation_write(
            ExactStatusRetentionOperation::reference(),
            select_field::<_, _, _, String, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountStatus"),
        )
        .operation_write(
            ExactStatusRetentionOperation::reference(),
            select_field::<_, _, _, String, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountLabel"),
        )
        .operation_read_field(
            ExactStatusRetentionOperation::reference(),
            select_field::<_, _, _, String, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountStatus"),
        )
        .operation_read_field(
            ExactStatusRetentionOperation::reference(),
            select_field::<_, _, _, String, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountLabel"),
        )
        .operation_emit(
            ExactStatusRetentionOperation::reference(),
            RetainedStatusEffect::reference(),
        )
        .operation(
            MultiFieldRetentionOperation::reference()
                .definition()
                .no_external_effect()
                .aftermath(crate::domain_computation::primary_graph::tests::fixture::schema_types::exact_preimage_retention::two_field_inverse())
                .finish(),
        )

        .operation_projection_work_budget(MultiFieldRetentionOperation::reference(), 32)
        .operation_requires_ability(
            MultiFieldRetentionOperation::reference(),
            ViewAccount::reference(),
        )
        .operation_write(
            MultiFieldRetentionOperation::reference(),
            select_field::<_, _, _, String, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountStatus"),
        )
        .operation_write(
            MultiFieldRetentionOperation::reference(),
            select_field::<_, _, _, String, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountLabel"),
        )
        .operation_read_field(
            MultiFieldRetentionOperation::reference(),
            select_field::<_, _, _, String, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountStatus"),
        )
        .operation_read_field(
            MultiFieldRetentionOperation::reference(),
            select_field::<_, _, _, String, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountLabel"),
        )
        .operation(
            MultiTouchOperation::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )

        .operation_projection_work_budget(MultiTouchOperation::reference(), 32)
        .operation_requires_ability(MultiTouchOperation::reference(), ViewAccount::reference())
        .operation_requires_ability(MultiTouchOperation::reference(), EditAccount::reference())
        .operation_write(MultiTouchOperation::reference(), select_field::<_, _, _, String, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountStatus"))
        .operation_read_field(MultiTouchOperation::reference(), select_field::<_, _, _, String, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountStatus"))
        .operation(
            ChangeOwnershipOperation::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )

        .operation_projection_work_budget(ChangeOwnershipOperation::reference(), 32)
        .operation_requires_ability(
            ChangeOwnershipOperation::reference(),
            ManageOwnership::reference(),
        )
        .operation_read_relation(
            ChangeOwnershipOperation::reference(),
            AccountOwner::reference(),
        )
        .operation_read_field(
            ChangeOwnershipOperation::reference(),
            select_field::<_, _, _, String, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountStatus"),
        )
        .operation_link(
            ChangeOwnershipOperation::reference(),
            AccountOwner::reference(),
        )
        .operation_unlink(
            ChangeOwnershipOperation::reference(),
            AccountOwner::reference(),
        )
        .operation(
            MutationFreeEmitOperation::reference()
                .definition()
                .external_effect(
                    MutationFreeExternalEffect::reference(),
                    worth_query_installation::facade::WorthQueryExternalEffectCorrelationFamily::new(
                        "test-mutation-free-rail",
                    )
                    .unwrap(),
                )
                .no_aftermath()
                .finish(),
        )

        .operation_projection_work_budget(MutationFreeEmitOperation::reference(), 8)
        .operation_emit(
            MutationFreeEmitOperation::reference(),
            MutationFreeExternalEffect::reference(),
        )
}
