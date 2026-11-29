use crate::schema::{Account, AccountRecords, AccountState, Identity};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_decl::facade::application_schema::{
    ApplicationDeclaredOperation, ApplicationSchemaDeclarationBuilder,
};

use crate::schema::{
    AccountIdentity, BankSchema, EstateAccount, FreezeEstateAccountOperation, Status,
};

impl ApplicationDeclaredOperation<BankSchema> for FreezeEstateAccountOperation {
    fn declare_access(
        schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
    ) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
        let operation = Self::reference();
        schema
            .operation_projection_work_budget(operation, 32)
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
                select_field::<_, _, _, <Status as RecordSelection>::Value, _, _>(
                    AccountRecords,
                    Account,
                    AccountState,
                    "Status",
                ),
            )
            .operation_read_relation(operation, EstateAccount::reference())
            .operation_write(
                operation,
                select_field::<_, _, _, <Status as RecordSelection>::Value, _, _>(
                    AccountRecords,
                    Account,
                    AccountState,
                    "Status",
                ),
            )
    }
}
