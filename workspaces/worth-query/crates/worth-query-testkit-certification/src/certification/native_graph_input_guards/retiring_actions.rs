//! Both replacement postures run installed native bodies, never test effect builders.
pub use super::{
    actions::{DenialBinding, ResultBinding},
    schema::*,
    selection_schema::*,
};
pub use serde::Serialize;
use worth_query_decl::facade::application_schema::fragment::select_field;
pub use worth_query_decl::facade::{
    application_operation::NoApplicationMutationOutputs, application_schema::*,
    worth_query_mutation_binding, worth_query_operation, worth_query_operation_creates,
    worth_query_operation_deletes, worth_query_operation_links, worth_query_operation_reads,
    worth_query_operation_unlinks, worth_query_operation_writes,
};
pub use worth_query_host::facade::primary_graph::WorthQueryOperationBodyDecision;
#[derive(Clone, Serialize)]
pub struct KeepSnapshot {
    pub row: String,
    pub identity: String,
    pub value: u64,
}
#[derive(Clone, Serialize)]
pub struct RetireSnapshot {
    pub row: String,
    pub identity: String,
    pub value: u64,
}
pub struct KeepInput;
pub struct RetireInput;
impl ApplicationStructuredValueBinding for KeepInput {
    type Value = KeepSnapshot;
    const IDENTITY_NAME: &'static str = "worth.query.retiring.keep-input.v1";
    const RETAIN_CANONICAL_INPUT: bool = true;
    const DECLARED_INPUT_FIELDS: &'static [ApplicationDeclaredInputMember] =
        &[ApplicationDeclaredInputMember::required_from_binding_macro(
            "value",
            |input: &KeepSnapshot| &raw const input.value,
        )];
    fn validate(_: &KeepSnapshot) -> Result<(), ApplicationValueValidationDenial> {
        Ok(())
    }
}
impl ApplicationStructuredValueBinding for RetireInput {
    type Value = RetireSnapshot;
    const IDENTITY_NAME: &'static str = "worth.query.retiring.retire-input.v1";
    const RETAIN_CANONICAL_INPUT: bool = true;
    const DECLARED_INPUT_FIELDS: &'static [ApplicationDeclaredInputMember] =
        &[ApplicationDeclaredInputMember::required_from_binding_macro(
            "value",
            |input: &RetireSnapshot| &raw const input.value,
        )];
    fn validate(_: &RetireSnapshot) -> Result<(), ApplicationValueValidationDenial> {
        Ok(())
    }
}
worth_query_operation!(pub Keep for Schema, input KeepInput);
worth_query_operation!(pub Retire for Schema, input RetireInput);
worth_query_operation_reads!(Keep => [Row, Snapshot, CurrentSnapshot]);
worth_query_operation_reads!(Retire => [Row, Snapshot, CurrentSnapshot]);

worth_query_operation_creates!(Keep=>[Snapshot]);
worth_query_operation_creates!(Retire=>[Snapshot]);
worth_query_operation_deletes!(Retire=>[Snapshot]);
worth_query_operation_links!(Keep=>[CurrentSnapshot]);
worth_query_operation_links!(Retire=>[CurrentSnapshot]);
worth_query_operation_unlinks!(Keep=>[CurrentSnapshot]);
worth_query_operation_unlinks!(Retire=>[CurrentSnapshot]);
pub fn keep_row(value: &KeepSnapshot) -> String {
    value.row.clone()
}
pub fn retire_row(value: &RetireSnapshot) -> String {
    value.row.clone()
}
worth_query_mutation_binding!(pub KeepBinding for KeepSnapshot,schema Schema,
identity "worth.query.retiring.keep-binding.v1", input KeepInput,operation Keep,result ResultBinding,
idempotency u64,identity "worth.query.retiring.keep-request.v1",decision WorthQueryOperationBodyDecision<Schema,Row>,denial DenialBinding,
handler identity "worth.query.retiring.keep-body.v1",program required,outputs NoApplicationMutationOutputs,
principal PrincipalBinding,mapping Mapping,principal_entity Principal,principal_identity u64,identity_binding U64ApplicationValueBinding,
scope RowIdentity, field select_field::<_, _, _, String, _, _>(InputModel, Row, RowFacts, "RowIdentity"),value keep_row,
);
worth_query_mutation_binding!(pub RetireBinding for RetireSnapshot,schema Schema,
identity "worth.query.retiring.retire-binding.v1", input RetireInput,operation Retire,result ResultBinding,
idempotency u64,identity "worth.query.retiring.retire-request.v1",decision WorthQueryOperationBodyDecision<Schema,Row>,denial DenialBinding,
handler identity "worth.query.retiring.retire-body.v1",program required,outputs NoApplicationMutationOutputs,
principal PrincipalBinding,mapping Mapping,principal_entity Principal,principal_identity u64,identity_binding U64ApplicationValueBinding,
scope RowIdentity, field select_field::<_, _, _, String, _, _>(InputModel, Row, RowFacts, "RowIdentity"),value retire_row,
);
pub fn keep_body() -> ApplicationOperationBody<Schema, Keep, KeepSnapshot> {
    Keep::reference()
        .body()
        .in_scope(Row::reference())
        .unwrap()
        .assign_input(
            select_field::<_, _, _, u64, _, _>(InputModel, Row, RowFacts, "RowValue"),
            worth_query_host::facade::declaration::application_schema::InputMember::required(
                "value",
                |input: &KeepSnapshot| &input.value,
            ),
        )
        .unwrap()
        .create_in_scope(Snapshot::reference(), "snapshot")
        .unwrap()
        .initialize_input(
            select_field::<_, _, _, String, _, _>(
                InputModel,
                Snapshot,
                SnapshotFacts,
                "SnapshotIdentity",
            ),
            "identity",
        )
        .unwrap()
        .initialize_input(
            select_field::<_, _, _, u64, _, _>(
                InputModel,
                Snapshot,
                SnapshotFacts,
                "SnapshotValue",
            ),
            "value",
        )
        .unwrap()
        .replace_from_scope(CurrentSnapshot::reference(), "current")
        .unwrap()
        .finish()
        .unwrap()
}
pub fn retire_body() -> ApplicationOperationBody<Schema, Retire, RetireSnapshot> {
    Retire::reference()
        .body()
        .in_scope(Row::reference())
        .unwrap()
        .assign_input(
            select_field::<_, _, _, u64, _, _>(InputModel, Row, RowFacts, "RowValue"),
            worth_query_host::facade::declaration::application_schema::InputMember::required(
                "value",
                |input: &RetireSnapshot| &input.value,
            ),
        )
        .unwrap()
        .create_in_scope(Snapshot::reference(), "snapshot")
        .unwrap()
        .initialize_input(
            select_field::<_, _, _, String, _, _>(
                InputModel,
                Snapshot,
                SnapshotFacts,
                "SnapshotIdentity",
            ),
            "identity",
        )
        .unwrap()
        .initialize_input(
            select_field::<_, _, _, u64, _, _>(
                InputModel,
                Snapshot,
                SnapshotFacts,
                "SnapshotValue",
            ),
            "value",
        )
        .unwrap()
        .replace_and_retire_from_scope(CurrentSnapshot::reference(), "current")
        .unwrap()
        .finish()
        .unwrap()
}
pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    schema
        .operation(
            Keep::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish()
                .with_body(keep_body())
                .unwrap(),
        )
        .operation(
            Retire::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish()
                .with_body(retire_body())
                .unwrap(),
        )
        .operation_read_field(
            Keep::reference(),
            select_field::<_, _, _, String, _, _>(InputModel, Row, RowFacts, "RowIdentity"),
        )
        .operation_read_field(
            Retire::reference(),
            select_field::<_, _, _, String, _, _>(InputModel, Row, RowFacts, "RowIdentity"),
        )
        .operation_projection_work_budget(Keep::reference(), 128)
        .operation_projection_work_budget(Retire::reference(), 128)
        .application_mutation_binding::<KeepBinding>()
        .application_mutation_binding::<RetireBinding>()
}
