//! Row edit, parent revision and audit share one installed native value and commit.
pub use super::{path_value_binding::BumpBinding, revision_query, schema::*};
pub use serde::Serialize;
use worth_query_decl::facade::application_schema::fragment::select_field;
pub use worth_query_decl::facade::{
    application_query::ApplicationQueryRootPath, application_schema::*, worth_query_operation,
    worth_query_operation_creates, worth_query_operation_reads, worth_query_operation_writes,
};
#[derive(Clone, Serialize)]
pub struct BumpRow {
    pub row: String,
    pub value: u64,
}
pub struct BumpInput;
impl ApplicationStructuredValueBinding for BumpInput {
    type Value = BumpRow;
    const IDENTITY_NAME: &'static str = "worth.query.path-value.input.v1";
    const RETAIN_CANONICAL_INPUT: bool = true;
    const DECLARED_INPUT_FIELDS: &'static [ApplicationDeclaredInputMember] =
        &[ApplicationDeclaredInputMember::required_from_binding_macro(
            "value",
            |input: &BumpRow| &raw const input.value,
        )];
    fn validate(_: &BumpRow) -> Result<(), ApplicationValueValidationDenial> {
        Ok(())
    }
}
worth_query_operation!(pub Bump for Schema, input BumpInput);
worth_query_operation_reads!(Bump => [Row, Parent, ParentRows]);

worth_query_operation_creates!(Bump => [Audit]);
pub fn body() -> ApplicationOperationBody<Schema, Bump, BumpRow> {
    let op = Bump::reference();
    let operands = op
        .requirement_operands()
        .query_context::<BumpBinding, _, _, _, _>("context", revision_query::definition())
        .unwrap();
    let expression = worth_foundational::expression_api::expressions()
        .reading_within(ApplicationOperationBodyExpression::PROFILE)
        .parse("context.revision + uint64(1)")
        .unwrap();
    let next = ApplicationOperationBodyValue::<Schema, Bump, U64ApplicationValueBinding>::admit(
        "next-revision",
        operands,
        expression,
    )
    .unwrap();
    op.body()
        .assign_value_at_path(
            ApplicationQueryRootPath::from(Row::reference()).reverse(ParentRows::reference()),
            select_field::<_, _, _, u64, _, _>(InputModel, Parent, ParentFacts, "ParentRevision"),
            &next,
        )
        .unwrap()
        .assign_input(
            select_field::<_, _, _, u64, _, _>(InputModel, Row, RowFacts, "RowValue"),
            worth_query_host::facade::declaration::application_schema::InputMember::required(
                "value",
                |input: &BumpRow| &input.value,
            ),
        )
        .unwrap()
        .create_in_scope(Audit::reference(), "revision-audit")
        .unwrap()
        .initialize_input(
            select_field::<_, _, _, String, _, _>(InputModel, Audit, AuditFacts, "AuditIdentity"),
            "row",
        )
        .unwrap()
        .initialize_value(
            select_field::<_, _, _, u64, _, _>(InputModel, Audit, AuditFacts, "AuditValue"),
            &next,
        )
        .unwrap()
        .finish()
        .unwrap()
}
