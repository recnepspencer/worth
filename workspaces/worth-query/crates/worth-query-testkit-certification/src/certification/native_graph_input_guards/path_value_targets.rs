//! Target-only writes protect their destination even when operands came from elsewhere.
pub use super::{
    actions::{DenialBinding, ResultBinding},
    schema::*,
};
pub use serde::Serialize;
use worth_query_decl::facade::application_schema::fragment::select_field;
pub use worth_query_decl::facade::{
    application_operation::NoApplicationMutationOutputs,
    application_query::ApplicationQueryRootPath, application_schema::*,
    worth_query_mutation_binding, worth_query_operation, worth_query_operation_reads,
    worth_query_operation_writes,
};
pub use worth_query_host::facade::primary_graph::WorthQueryOperationBodyDecision;
#[derive(Clone, Serialize)]
pub struct CopyRow {
    pub row: String,
}
#[derive(Clone, Serialize)]
pub struct AliasRow {
    pub row: String,
}
pub struct CopyInput;
pub struct AliasInput;
impl ApplicationStructuredValueBinding for CopyInput {
    type Value = CopyRow;
    const IDENTITY_NAME: &'static str = "worth.query.path-value.copy-input.v1";
    const RETAIN_CANONICAL_INPUT: bool = true;
    fn validate(_: &CopyRow) -> Result<(), ApplicationValueValidationDenial> {
        Ok(())
    }
}
impl ApplicationStructuredValueBinding for AliasInput {
    type Value = AliasRow;
    const IDENTITY_NAME: &'static str = "worth.query.path-value.alias-input.v1";
    const RETAIN_CANONICAL_INPUT: bool = true;
    fn validate(_: &AliasRow) -> Result<(), ApplicationValueValidationDenial> {
        Ok(())
    }
}
worth_query_operation!(pub Copy for Schema, input CopyInput);
worth_query_operation!(pub Alias for Schema, input AliasInput);
worth_query_operation_reads!(Copy => [Row, Parent, ParentRows]);
worth_query_operation_reads!(Alias => [Row, Parent, ParentRows]);

pub fn copy_row(input: &CopyRow) -> String {
    input.row.clone()
}
pub fn alias_row(input: &AliasRow) -> String {
    input.row.clone()
}
worth_query_mutation_binding!(pub CopyBinding for CopyRow, schema Schema,
identity "worth.query.path-value.copy-binding.v1", input CopyInput, operation Copy, result ResultBinding,
idempotency u64, identity "worth.query.path-value.copy-request.v1",
decision WorthQueryOperationBodyDecision<Schema, Row>, denial DenialBinding,
handler identity "worth.query.path-value.copy-body.v1", program required, outputs NoApplicationMutationOutputs,
principal PrincipalBinding, mapping Mapping, principal_entity Principal, principal_identity u64, identity_binding U64ApplicationValueBinding,
scope RowIdentity, field select_field::<_, _, _, String, _, _>(InputModel, Row, RowFacts, "RowIdentity"), value copy_row,
);
worth_query_mutation_binding!(pub AliasBinding for AliasRow, schema Schema,
identity "worth.query.path-value.alias-binding.v1", input AliasInput, operation Alias, result ResultBinding,
idempotency u64, identity "worth.query.path-value.alias-request.v1",
decision WorthQueryOperationBodyDecision<Schema, Row>, denial DenialBinding,
handler identity "worth.query.path-value.alias-body.v1", program required, outputs NoApplicationMutationOutputs,
principal PrincipalBinding, mapping Mapping, principal_entity Principal, principal_identity u64, identity_binding U64ApplicationValueBinding,
scope RowIdentity, field select_field::<_, _, _, String, _, _>(InputModel, Row, RowFacts, "RowIdentity"), value alias_row,
);
pub fn value<O, I>(
    operation: ApplicationOperationRef<Schema, O, I>,
) -> ApplicationOperationBodyValue<Schema, O, U64ApplicationValueBinding> {
    ApplicationOperationBodyValue::admit(
        "row-value",
        operation
            .requirement_operands()
            .field(
                "value",
                select_field::<_, _, _, u64, _, _>(InputModel, Row, RowFacts, "RowValue"),
            )
            .unwrap(),
        worth_foundational::expression_api::expressions()
            .reading_within(ApplicationOperationBodyExpression::PROFILE)
            .parse("value")
            .unwrap(),
    )
    .unwrap()
}
pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    let copy = Copy::reference();
    let copied = value(copy);
    let body = copy
        .body()
        .assign_value_at_path(
            ApplicationQueryRootPath::from(Row::reference()).reverse(ParentRows::reference()),
            select_field::<_, _, _, u64, _, _>(InputModel, Parent, ParentFacts, "ParentRevision"),
            &copied,
        )
        .unwrap()
        .finish()
        .unwrap();
    let alias = Alias::reference();
    let copied = value(alias);
    let alias_body = alias
        .body()
        .assign_value_at_path(
            ApplicationQueryRootPath::from(Row::reference()).reverse(ParentRows::reference()),
            select_field::<_, _, _, u64, _, _>(InputModel, Parent, ParentFacts, "ParentRevision"),
            &copied,
        )
        .unwrap()
        .assign_value_at_path(
            ApplicationQueryRootPath::from(Row::reference())
                .reverse(ParentRows::reference())
                .forward(ParentRows::reference())
                .reverse(ParentRows::reference()),
            select_field::<_, _, _, u64, _, _>(InputModel, Parent, ParentFacts, "ParentRevision"),
            &copied,
        )
        .unwrap()
        .finish()
        .unwrap();
    schema
        .operation(
            copy.definition()
                .no_external_effect()
                .no_aftermath()
                .finish()
                .with_body(body)
                .unwrap(),
        )
        .operation(
            alias
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish()
                .with_body(alias_body)
                .unwrap(),
        )
        .operation_read_field(
            copy,
            select_field::<_, _, _, String, _, _>(InputModel, Row, RowFacts, "RowIdentity"),
        )
        .operation_read_field(
            alias,
            select_field::<_, _, _, String, _, _>(InputModel, Row, RowFacts, "RowIdentity"),
        )
        .operation_projection_work_budget(copy, 256)
        .operation_projection_work_budget(alias, 256)
        .application_mutation_binding::<CopyBinding>()
        .application_mutation_binding::<AliasBinding>()
}
