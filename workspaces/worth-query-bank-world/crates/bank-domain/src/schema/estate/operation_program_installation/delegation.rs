use crate::schema::{
    Account, AccountRecords, Branch, BranchIdentity, CapabilityGrant, CapabilityGrantRecord,
    EstateCase, EstateCaseRecord, EstateRecords, Identity, Institution, InstitutionIdentity,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationBuilder;

use super::super::*;
use crate::schema::{AccountIdentity, BankSchema, InstitutionIdentityField};

pub(super) fn install(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    let operation = DelegateEstateCapabilityOperation::reference();
    schema
        .operation_projection_work_budget(operation, 160)
        .operation_read_field(
            operation,
            select_field::<_, _, _, <EstateCaseIdentityField as RecordSelection>::Value, _, _>(
                EstateRecords,
                EstateCase,
                EstateCaseRecord,
                "EstateCaseIdentityField",
            ),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <AccountIdentity as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                Identity,
                "AccountIdentity",
            ),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <InstitutionIdentityField as RecordSelection>::Value, _, _>(
                AccountRecords,
                Institution,
                InstitutionIdentity,
                "InstitutionIdentityField",
            ),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <BranchIdentityField as RecordSelection>::Value, _, _>(
                EstateRecords,
                Branch,
                BranchIdentity,
                "BranchIdentityField",
            ),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <CapabilityGrantIdentityField as RecordSelection>::Value, _, _>(
                EstateRecords,
                CapabilityGrant,
                CapabilityGrantRecord,
                "CapabilityGrantIdentityField",
            ),
        )
        .operation_read_relation(operation, EstateBranch::reference())
        .operation_read_relation(operation, BranchInstitution::reference())
        .operation_read_relation(operation, EstateAccount::reference())
}
