use crate::schema::{
    AccountRecords, DeathNotice, DeathNoticeRecord, EstateRecords, Principal, PrincipalIdentity,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationBuilder;

use crate::schema::{
    BankSchema, DeathNoticeIdentityField, DeathNoticeStatusField, DeathNoticeSubject,
    EstateDeathNotice, EstateDeathNotificationEffect, EstateDeceased, NotifyDeathEstateOperation,
    PrincipalIdentityField,
};

pub(super) fn install(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    let operation = NotifyDeathEstateOperation::reference();
    schema
        .operation_projection_work_budget(operation, 48)
        .operation_read_field(
            operation,
            select_field::<_, _, _, <DeathNoticeIdentityField as RecordSelection>::Value, _, _>(
                EstateRecords,
                DeathNotice,
                DeathNoticeRecord,
                "DeathNoticeIdentityField",
            ),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <DeathNoticeStatusField as RecordSelection>::Value, _, _>(
                EstateRecords,
                DeathNotice,
                DeathNoticeRecord,
                "DeathNoticeStatusField",
            ),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <PrincipalIdentityField as RecordSelection>::Value, _, _>(
                AccountRecords,
                Principal,
                PrincipalIdentity,
                "PrincipalIdentityField",
            ),
        )
        .operation_read_relation(operation, EstateDeathNotice::reference())
        .operation_read_relation(operation, DeathNoticeSubject::reference())
        .operation_read_relation(operation, EstateDeceased::reference())
        .operation_write(
            operation,
            select_field::<_, _, _, <DeathNoticeStatusField as RecordSelection>::Value, _, _>(
                EstateRecords,
                DeathNotice,
                DeathNoticeRecord,
                "DeathNoticeStatusField",
            ),
        )
        .operation_emit(operation, EstateDeathNotificationEffect::reference())
}
