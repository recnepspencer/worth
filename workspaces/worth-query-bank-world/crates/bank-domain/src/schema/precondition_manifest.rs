use crate::schema::{Account, AccountRecords, AccountState};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationBuilder;

use super::{AccountingRevision, BankSchema, SendMoneyOperation, Status};

pub(super) fn install_payment_preconditions(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    schema
        .operation_expected_version(
            SendMoneyOperation::reference(),
            select_field::<_, _, _, <AccountingRevision as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountState,
                "AccountingRevision",
            ),
        )
        .operation_expected_fact(
            SendMoneyOperation::reference(),
            select_field::<_, _, _, <Status as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountState,
                "Status",
            ),
        )
}
