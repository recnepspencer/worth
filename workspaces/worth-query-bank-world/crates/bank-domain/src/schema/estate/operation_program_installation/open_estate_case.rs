use crate::schema::{DeathNotice, DeathNoticeRecord, EstateCase, EstateCaseRecord, EstateRecords};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationBuilder;

use crate::schema::{
    BankSchema, DeathNoticeIdentityField, DeathNoticeStatusField, EstateCaseIdentityField,
    EstateCaseStatusField, EstateDeathNotice, OpenEstateCaseOperation,
};

pub(super) fn install(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    let operation = OpenEstateCaseOperation::reference();
    schema
        .operation_projection_work_budget(operation, 40)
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
            select_field::<_, _, _, <EstateCaseStatusField as RecordSelection>::Value, _, _>(
                EstateRecords,
                EstateCase,
                EstateCaseRecord,
                "EstateCaseStatusField",
            ),
        )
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
        .operation_read_relation(operation, EstateDeathNotice::reference())
        .operation_write(
            operation,
            select_field::<_, _, _, <EstateCaseStatusField as RecordSelection>::Value, _, _>(
                EstateRecords,
                EstateCase,
                EstateCaseRecord,
                "EstateCaseStatusField",
            ),
        )
}
