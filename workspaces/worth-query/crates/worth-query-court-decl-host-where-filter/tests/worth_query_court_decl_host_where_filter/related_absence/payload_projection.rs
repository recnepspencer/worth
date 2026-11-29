//! A nested result reads each actual edge, even when the target is shared.
use super::schema::*;
use super::{install, run_mutate, task, MutateBoard};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::{
    application_query::*, application_schema::*, worth_query_application_query,
    worth_query_portable_type, worth_query_query_binding, worth_query_structured_value_binding,
};
use worth_query_host::facade::{
    application_entry::WorthQueryApplicationRequestExt, primary_graph::*,
};
use worth_query_testkit_document_retention::facade::document_retention_model::operator_identity::{
    authenticate_operator, request_scope,
};

#[derive(Clone, Debug, WorthValue)]
pub struct PayloadIntent {
    project: u64,
}

#[derive(Clone, Debug)]
pub struct PayloadRow {
    task: u64,
    blockers: Vec<u64>,
}

pub struct StrengthSlot;
pub struct BlockersSlot;
worth_query_portable_type!(StrengthSlot => "related-absence.payload.strength");
worth_query_portable_type!(BlockersSlot => "related-absence.payload.blockers");
worth_query_structured_value_binding!(pub PayloadInput for PayloadIntent { identity: "related-absence.payload.input" });
worth_query_structured_value_binding!(pub PayloadResult for PayloadRow { identity: "related-absence.payload.result" });
worth_query_structured_value_binding!(pub PayloadChild for () { identity: "related-absence.payload.child" });
worth_query_application_query!(pub PayloadQuery for Schema,
    identity "related-absence.payload.query", parameters super::queries::ParametersBinding,
    result PayloadResult, scope Project => "Project", name "blocker_payloads");
worth_query_query_binding!(pub PayloadBinding for PayloadIntent, schema Schema,
    identity "related-absence.payload.binding", input PayloadInput,
    query PayloadQuery, parameters super::queries::ParametersBinding => |_: &PayloadIntent| ApplicationQueryParameterSet::new(),
    result PayloadResult, principal PrincipalBinding, mapping ExternalMapping,
    principal_entity Principal, principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope ProjectKey, field select_field::<_, _, _, u64, _, _>(Board, Project, ProjectFacts, "ProjectKey"), value project, limits results 64);

fn project(input: PayloadIntent) -> u64 {
    input.project
}

fn blockers() -> ApplicationQueryResultRelationRef<
    PayloadQuery,
    BlockersSlot,
    Schema,
    BlockedBy,
    Task,
    Task,
    ForwardResultTraversal,
    ManyResults,
> {
    ApplicationQueryResultRelationRef::forward_many("blockers", BlockedBy::reference())
}

fn strength() -> ApplicationQueryResultFieldRef<PayloadQuery, StrengthSlot, Schema, Strength> {
    ApplicationQueryResultFieldRef::new(
        "strength",
        worth_query_decl::facade::application_schema::fragment::select_relation_field::<
            _,
            _,
            _,
            _,
            u64,
            _,
            _,
            _,
        >(Board, Task, BlockedBy, EdgeFacts, "Strength"),
    )
}

impl WorthQueryApplicationProjection<Schema, PayloadQuery> for PayloadRow {
    fn project(
        row: &WorthQueryApplicationProjectionRow<'_, Schema, PayloadQuery>,
    ) -> Result<Self, WorthQueryApplicationProjectionDenial> {
        Ok(Self {
            task: row.field(super::queries::key())?,
            blockers: row
                .many(blockers())?
                .iter()
                .map(|child| child.field(strength()))
                .collect::<Result<_, _>>()?,
        })
    }
}

pub(super) fn definition() -> ApplicationQueryDefinitionBuilder<
    Schema,
    PayloadQuery,
    super::queries::Parameters,
    PayloadRow,
    Project,
> {
    let child =
        ApplicationQueryResultShapeBuilder::<Schema, PayloadQuery, Task, (), PayloadChild>::new(
            Task::reference(),
        )
        .relation_field(strength());
    let shape = ApplicationQueryResultShapeBuilder::<
        Schema,
        PayloadQuery,
        Task,
        PayloadRow,
        PayloadResult,
    >::new(Task::reference())
    .field(super::queries::key())
    .relation(blockers(), child);
    ApplicationQueryDefinitionBuilder::declare(PayloadQuery::reference())
        .root(Task::reference())
        .scope(Project::reference())
        .result_shape(shape.build())
        .cardinality(ApplicationQueryCardinality::Many)
        .disclosure(ApplicationQueryDisclosureContract::public())
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
        .lanes(ApplicationQueryLaneEligibility::one_shot())
        .public()
        .root_path(
            ApplicationQueryRootPath::from(Project::reference()).forward(Contains::reference()),
        )
        .order_by(
            super::queries::key(),
            ApplicationQueryOrderingDirection::Ascending,
        )
}

#[test]
fn projects_each_incoming_edge_payload_for_a_shared_target() {
    let host = install(
        &[
            task(1, 1, "open", 1),
            task(2, 1, "open", 2),
            task(3, 2, "open", 3),
        ],
        &[],
    );
    for (task, value) in [(1, 17), (2, 29)] {
        run_mutate(
            &host,
            MutateBoard {
                project: 1,
                op: 2,
                task,
                other: 3,
                text: value.to_string(),
            },
            task,
        );
    }
    let scope = request_scope();
    let principal = authenticate_operator(host.installed_schema(), &scope);
    let request = host.runtime().request(&principal, &scope);
    let result = request
        .query(PayloadIntent { project: 1 })
        .execute()
        .unwrap();
    assert_eq!(
        result
            .rows()
            .iter()
            .map(|row| (row.task, row.blockers.as_slice()))
            .collect::<Vec<_>>(),
        [(1, &[17][..]), (2, &[29][..])],
    );
    run_mutate(
        &host,
        MutateBoard {
            project: 1,
            op: 3,
            task: 2,
            other: 3,
            text: "29".to_owned(),
        },
        3,
    );
    let result = request
        .query(PayloadIntent { project: 1 })
        .execute()
        .unwrap();
    assert_eq!(result.rows()[0].blockers, [17]);
    assert!(result.rows()[1].blockers.is_empty());
}
