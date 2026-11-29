//! Native captures and path assignments compose once; no test executor builds effects.
pub use super::{super::revision_query, binding::*, schema::*};
pub use crate::facade::certification::peer_audit::{
    Journal, JournalActor, JournalName, JournalRevision, ParentJournal,
};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
pub use worth_query_decl::facade::{
    application_query::ApplicationQueryRootPath, worth_query_operation,
    worth_query_operation_creates, worth_query_operation_links, worth_query_operation_reads,
    worth_query_operation_writes, worth_query_structured_value_binding,
};
#[macro_export]
macro_rules! worlds_certification_native_graph_input_guards_path_signing_declaration_rs_operation {
    ($input:ident,$input_binding:ident,$operation:ident,$entity:ty,$history:ty,[$($field:ty),+])=>{
        #[derive(Clone,serde::Serialize)]pub struct $input(pub String);
        worth_query_structured_value_binding!(pub $input_binding for $input {identity:concat!("worth.query.signed-path.input.",stringify!($input)),capture_input:true});
        worth_query_operation!(pub $operation for Schema,input $input_binding);
        worth_query_operation_reads!($operation=>[Row,Parent,ParentRows]);

        worth_query_operation_creates!($operation=>[$entity]);
        worth_query_operation_links!($operation=>[$history]);
    };
}
pub use crate::worlds_certification_native_graph_input_guards_path_signing_declaration_rs_operation as operation;
operation!(
    SignGraph,
    GraphInput,
    GraphSign,
    GraphEvidence,
    GraphHistory,
    [
        ParentRevision,
        SignedValue,
        SignedRevision,
        SignedCompany,
        GraphActor,
        GraphProvenance
    ]
);
operation!(
    SignGraphAlias,
    GraphAliasInput,
    GraphAliasSign,
    GraphEvidence,
    GraphHistory,
    [
        ParentRevision,
        SignedValue,
        SignedRevision,
        SignedCompany,
        GraphActor,
        GraphProvenance
    ]
);
operation!(
    SignScopeAlias,
    ScopeAliasInput,
    ScopeAliasSign,
    ScopeEvidence,
    ScopeHistory,
    [RowValue, ScopeValue, ScopeActor, ScopeProvenance]
);
worth_query_operation_creates!(GraphSign=>[Journal]);
worth_query_operation_links!(GraphSign=>[ParentJournal]);

pub fn parent() -> ApplicationQueryRootPath<Schema, Row, Parent> {
    ApplicationQueryRootPath::from(Row::reference()).reverse(ParentRows::reference())
}
pub fn graph_body() -> ApplicationOperationBody<Schema, GraphSign, SignGraph> {
    let op = GraphSign::reference();
    let next =
        ApplicationOperationBodyValue::<Schema, GraphSign, U64ApplicationValueBinding>::admit(
            "next-revision",
            op.requirement_operands()
                .query_context::<GraphBinding, _, _, _, _>("context", revision_query::definition())
                .unwrap(),
            worth_foundational::expression_api::expressions()
                .reading_within(ApplicationOperationBodyExpression::PROFILE)
                .parse("context.revision + uint64(1)")
                .unwrap(),
        )
        .unwrap();
    op.body()
        .in_scope(Row::reference())
        .unwrap()
        .assign_value_at_path(
            parent(),
            select_field::<_, _, _, u64, _, _>(InputModel, Parent, ParentFacts, "ParentRevision"),
            &next,
        )
        .unwrap()
        .create_in_scope(GraphEvidence::reference(), "verification")
        .unwrap()
        .capture_from_scope(
            select_field::<_, _, _, u64, _, _>(InputModel, Row, RowFacts, "RowValue"),
            select_field::<_, _, _, u64, _, _>(
                InputModel,
                GraphEvidence,
                GraphFacts,
                "SignedValue",
            ),
            ApplicationOperationBodyCaptureRole::Subject,
        )
        .unwrap()
        .capture_from_path(
            parent(),
            select_field::<_, _, _, String, _, _>(InputModel, Parent, ParentFacts, "Company"),
            select_field::<_, _, _, String, _, _>(
                InputModel,
                GraphEvidence,
                GraphFacts,
                "SignedCompany",
            ),
            ApplicationOperationBodyCaptureRole::Subject,
        )
        .unwrap()
        .capture_from_path(
            parent(),
            select_field::<_, _, _, u64, _, _>(InputModel, Parent, ParentFacts, "ParentRevision"),
            select_field::<_, _, _, u64, _, _>(
                InputModel,
                GraphEvidence,
                GraphFacts,
                "SignedRevision",
            ),
            ApplicationOperationBodyCaptureRole::AuditContext,
        )
        .unwrap()
        .signed_by::<GraphBinding>(
            select_field::<_, _, _, u64, _, _>(InputModel, GraphEvidence, GraphFacts, "GraphActor"),
            select_field::<_, _, _, <GraphProvenance as RecordSelection>::Value, _, _>(
                InputModel,
                GraphEvidence,
                GraphFacts,
                "GraphProvenance",
            ),
            "path-verification",
        )
        .unwrap()
        .link_from_scope(GraphHistory::reference(), "history")
        .unwrap()
        .with_peer(Journal::reference(), "signed-audit", |audit| {
            audit
                .initialize(
                    select_field::<_, _, _, String, _, _>(
                        InputModel,
                        Journal,
                        crate::facade::certification::peer_audit::JournalFacts,
                        "JournalName",
                    ),
                    "signed".to_string(),
                )?
                .initialize_value(
                    select_field::<_, _, _, u64, _, _>(
                        InputModel,
                        Journal,
                        crate::facade::certification::peer_audit::JournalFacts,
                        "JournalRevision",
                    ),
                    &next,
                )?
                .initialize_from_principal_identity::<GraphBinding>(select_field::<
                    _,
                    _,
                    _,
                    u64,
                    _,
                    _,
                >(
                    InputModel,
                    Journal,
                    crate::facade::certification::peer_audit::JournalFacts,
                    "JournalActor",
                ))?
                .link_from_path(parent(), ParentJournal::reference(), "parent-audit")
        })
        .unwrap()
        .finish()
        .unwrap()
}
pub fn graph_alias_body() -> ApplicationOperationBody<Schema, GraphAliasSign, SignGraphAlias> {
    let op = GraphAliasSign::reference();
    let next =
        ApplicationOperationBodyValue::<Schema, GraphAliasSign, U64ApplicationValueBinding>::admit(
            "next-revision",
            op.requirement_operands()
                .query_context::<GraphAliasBinding, _, _, _, _>(
                    "context",
                    revision_query::definition(),
                )
                .unwrap(),
            worth_foundational::expression_api::expressions()
                .reading_within(ApplicationOperationBodyExpression::PROFILE)
                .parse("context.revision + uint64(1)")
                .unwrap(),
        )
        .unwrap();
    op.body()
        .in_scope(Row::reference())
        .unwrap()
        .assign_value_at_path(
            parent()
                .forward(ParentRows::reference())
                .reverse(ParentRows::reference()),
            select_field::<_, _, _, u64, _, _>(InputModel, Parent, ParentFacts, "ParentRevision"),
            &next,
        )
        .unwrap()
        .create_in_scope(GraphEvidence::reference(), "verification")
        .unwrap()
        .capture_from_scope(
            select_field::<_, _, _, u64, _, _>(InputModel, Row, RowFacts, "RowValue"),
            select_field::<_, _, _, u64, _, _>(
                InputModel,
                GraphEvidence,
                GraphFacts,
                "SignedValue",
            ),
            ApplicationOperationBodyCaptureRole::Subject,
        )
        .unwrap()
        .capture_from_path(
            parent(),
            select_field::<_, _, _, String, _, _>(InputModel, Parent, ParentFacts, "Company"),
            select_field::<_, _, _, String, _, _>(
                InputModel,
                GraphEvidence,
                GraphFacts,
                "SignedCompany",
            ),
            ApplicationOperationBodyCaptureRole::Subject,
        )
        .unwrap()
        .capture_from_path(
            parent(),
            select_field::<_, _, _, u64, _, _>(InputModel, Parent, ParentFacts, "ParentRevision"),
            select_field::<_, _, _, u64, _, _>(
                InputModel,
                GraphEvidence,
                GraphFacts,
                "SignedRevision",
            ),
            ApplicationOperationBodyCaptureRole::Subject,
        )
        .unwrap()
        .signed_by::<GraphAliasBinding>(
            select_field::<_, _, _, u64, _, _>(InputModel, GraphEvidence, GraphFacts, "GraphActor"),
            select_field::<_, _, _, <GraphProvenance as RecordSelection>::Value, _, _>(
                InputModel,
                GraphEvidence,
                GraphFacts,
                "GraphProvenance",
            ),
            "path-verification",
        )
        .unwrap()
        .link_from_scope(GraphHistory::reference(), "history")
        .unwrap()
        .finish()
        .unwrap()
}
pub fn scope_alias_body() -> ApplicationOperationBody<Schema, ScopeAliasSign, SignScopeAlias> {
    let op = ScopeAliasSign::reference();
    let next =
        ApplicationOperationBodyValue::<Schema, ScopeAliasSign, U64ApplicationValueBinding>::admit(
            "next-revision",
            op.requirement_operands()
                .query_context::<ScopeAliasBinding, _, _, _, _>(
                    "context",
                    revision_query::definition(),
                )
                .unwrap(),
            worth_foundational::expression_api::expressions()
                .reading_within(ApplicationOperationBodyExpression::PROFILE)
                .parse("context.revision + uint64(1)")
                .unwrap(),
        )
        .unwrap();
    op.body()
        .in_scope(Row::reference())
        .unwrap()
        .assign_value_at_path(
            parent().forward(ParentRows::reference()),
            select_field::<_, _, _, u64, _, _>(InputModel, Row, RowFacts, "RowValue"),
            &next,
        )
        .unwrap()
        .create_in_scope(ScopeEvidence::reference(), "scope-verification")
        .unwrap()
        .capture_from_scope(
            select_field::<_, _, _, u64, _, _>(InputModel, Row, RowFacts, "RowValue"),
            select_field::<_, _, _, u64, _, _>(InputModel, ScopeEvidence, ScopeFacts, "ScopeValue"),
            ApplicationOperationBodyCaptureRole::Subject,
        )
        .unwrap()
        .signed_by::<ScopeAliasBinding>(
            select_field::<_, _, _, u64, _, _>(InputModel, ScopeEvidence, ScopeFacts, "ScopeActor"),
            select_field::<_, _, _, <ScopeProvenance as RecordSelection>::Value, _, _>(
                InputModel,
                ScopeEvidence,
                ScopeFacts,
                "ScopeProvenance",
            ),
            "path-verification",
        )
        .unwrap()
        .link_from_scope(ScopeHistory::reference(), "history")
        .unwrap()
        .finish()
        .unwrap()
}
pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    super::query::declare(super::schema::declare(schema))
        .operation(
            GraphSign::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish()
                .with_body(graph_body())
                .unwrap(),
        )
        .operation(
            GraphAliasSign::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish()
                .with_body(graph_alias_body())
                .unwrap(),
        )
        .operation(
            ScopeAliasSign::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish()
                .with_body(scope_alias_body())
                .unwrap(),
        )
        .operation_read_field(
            GraphSign::reference(),
            select_field::<_, _, _, String, _, _>(InputModel, Row, RowFacts, "RowIdentity"),
        )
        .operation_read_field(
            GraphAliasSign::reference(),
            select_field::<_, _, _, String, _, _>(InputModel, Row, RowFacts, "RowIdentity"),
        )
        .operation_read_field(
            ScopeAliasSign::reference(),
            select_field::<_, _, _, String, _, _>(InputModel, Row, RowFacts, "RowIdentity"),
        )
        .operation_projection_work_budget(GraphSign::reference(), 512)
        .operation_projection_work_budget(GraphAliasSign::reference(), 512)
        .operation_projection_work_budget(ScopeAliasSign::reference(), 512)
        .application_mutation_binding::<GraphBinding>()
        .application_mutation_binding::<GraphAliasBinding>()
        .application_mutation_binding::<ScopeAliasBinding>()
}
