//! An indexed edge predicate, root filter, and ordered child projection share one read.
use std::num::NonZeroUsize;
use worth_query_decl::facade::application_schema::fragment::select_field;

use super::schema::*;
use super::{install, run_mutate, task, MutateBoard};
use worth_query_decl::facade::{
    application_query::*, application_schema::*, worth_query_application_query,
    worth_query_portable_type, worth_query_query_binding, worth_query_structured_value_binding,
};
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_query::read_execution::observe_collection_reads_for_test;
use worth_query_host::facade::application_entry::WorthQueryApplicationRequestExt;
use worth_query_host::facade::primary_graph::*;
use worth_query_testkit_document_retention::facade::document_retention_model::operator_identity::{
    authenticate_operator, request_scope,
};

#[derive(Clone, Debug, WorthValue)]
pub struct FusedWindowIntent {
    project: u64,
}
#[derive(Clone, Debug)]
pub struct FusedWindowRow {
    key: u64,
    blockers: Vec<u64>,
}
pub struct BlockerKeySlot;
pub struct BlockersSlot;
worth_query_portable_type!(BlockerKeySlot => "related-absence.fused-window.blocker-key");
worth_query_portable_type!(BlockersSlot => "related-absence.fused-window.blockers");
worth_query_structured_value_binding!(pub FusedWindowInput for FusedWindowIntent { identity: "related-absence.fused-window.input" });
worth_query_structured_value_binding!(pub FusedWindowResult for FusedWindowRow { identity: "related-absence.fused-window.row" });
worth_query_structured_value_binding!(pub FusedWindowChild for () { identity: "related-absence.fused-window.child" });
worth_query_application_query!(pub FusedWindowQuery for Schema,
    identity "related-absence.fused-window.query", parameters super::queries::ParametersBinding,
    result FusedWindowResult, scope Project => "Project", name "fused_edge_window");
worth_query_query_binding!(pub FusedWindowBinding for FusedWindowIntent, schema Schema,
    identity "related-absence.fused-window.binding", input FusedWindowInput,
    query FusedWindowQuery, parameters super::queries::ParametersBinding => |_: &FusedWindowIntent| ApplicationQueryParameterSet::new(),
    result FusedWindowResult, principal PrincipalBinding, mapping ExternalMapping,
    principal_entity Principal, principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope ProjectKey, field select_field::<_, _, _, u64, _, _>(Board, Project, ProjectFacts, "ProjectKey"), value project, limits results 64);

fn project(input: FusedWindowIntent) -> u64 {
    input.project
}

type BlockerRelation = ApplicationQueryResultRelationRef<
    FusedWindowQuery,
    BlockersSlot,
    Schema,
    BlockedBy,
    Task,
    Task,
    ForwardResultTraversal,
    ManyResults,
>;

fn blockers() -> BlockerRelation {
    ApplicationQueryResultRelationRef::forward_many("blockers", BlockedBy::reference())
}

fn blocker_key() -> ApplicationQueryResultFieldRef<FusedWindowQuery, BlockerKeySlot, Schema, TaskKey>
{
    ApplicationQueryResultFieldRef::new(
        "blocker_key",
        select_field::<_, _, _, u64, _, _>(Board, Task, TaskFacts, "TaskKey"),
    )
}

impl WorthQueryApplicationProjection<Schema, FusedWindowQuery> for FusedWindowRow {
    fn project(
        row: &WorthQueryApplicationProjectionRow<'_, Schema, FusedWindowQuery>,
    ) -> Result<Self, WorthQueryApplicationProjectionDenial> {
        Ok(Self {
            key: row.field(super::queries::key())?,
            blockers: row
                .many(blockers())?
                .iter()
                .map(|child| child.field(blocker_key()))
                .collect::<Result<_, _>>()?,
        })
    }
}

pub(super) fn definition() -> ApplicationQueryDefinitionBuilder<
    Schema,
    FusedWindowQuery,
    super::queries::Parameters,
    FusedWindowRow,
    Project,
> {
    let shape =
        ApplicationQueryResultShapeBuilder::<
            Schema,
            FusedWindowQuery,
            Task,
            FusedWindowRow,
            FusedWindowResult,
        >::new(Task::reference())
        .field(super::queries::key())
        .relation(
            blockers(),
            ApplicationQueryResultShapeBuilder::<
                Schema,
                FusedWindowQuery,
                Task,
                (),
                FusedWindowChild,
            >::new(Task::reference())
            .field(blocker_key()),
        );
    let high_rank = ApplicationQueryWhereFilterOperands::new()
        .field(
            "rank",
            select_field::<_, _, _, i64, _, _>(Board, Task, TaskFacts, "Rank"),
        )
        .and_then(|operands| operands.parse("rank >= 450"))
        .unwrap();
    ApplicationQueryDefinitionBuilder::declare(FusedWindowQuery::reference())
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
        .where_filter(high_rank)
        .where_related_exists(
            ApplicationQueryRelatedPredicate::forward(BlockedBy::reference())
                .where_relation_field_equal_value(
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
                    ApplicationEncodedScalarValue::<U64ApplicationValueBinding>::try_new(7)
                        .unwrap(),
                ),
        )
        .order_by(
            super::queries::key(),
            ApplicationQueryOrderingDirection::Descending,
        )
        .order_by(blocker_key(), ApplicationQueryOrderingDirection::Ascending)
}

#[test]
fn filtered_edge_window_projects_ten_roots_and_orders_their_children() {
    let mut tasks: Vec<_> = (1..=500)
        .map(|key| task(key, 1, "open", key as i64))
        .collect();
    tasks.extend([task(501, 2, "open", 0), task(502, 2, "open", 0)]);
    let unweighted: Vec<_> = (440..=500).map(|key| (key, 502)).collect();
    let host = install(&tasks, &unweighted);
    for key in (440..=500).step_by(2) {
        run_mutate(
            &host,
            MutateBoard {
                project: 1,
                op: 2,
                task: key,
                other: 501,
                text: String::new(),
            },
            key,
        );
    }
    let scope = request_scope();
    let principal = authenticate_operator(host.installed_schema(), &scope);
    let read = |window| {
        host.runtime()
            .request(&principal, &scope)
            .query(FusedWindowIntent { project: 1 })
            .window(window)
            .execute()
            .unwrap()
    };
    let width = NonZeroUsize::new(10).unwrap();
    let (first, native) =
        observe_collection_reads_for_test(|| read(WorthQueryApplicationRootWindow::first(width)));
    assert_eq!(native.collection_plans, 1);
    assert_eq!(native.related_plans, 10);
    assert!(native.projected_revisions >= 10);
    assert_eq!(native.detached_revisions_after_projection, 0);
    assert_eq!(
        first
            .receipt()
            .inspect()
            .read_work()
            .projected_record_count(),
        30
    );
    assert!(first
        .receipt()
        .inspect()
        .observation()
        .and_then(|observation| observation.relation_field_index_generations().next())
        .is_some());
    let mut page = first.into_root_window_page().unwrap();
    for expected in [
        (482..=500).rev().step_by(2).collect::<Vec<_>>(),
        (462..=480).rev().step_by(2).collect(),
        vec![460, 458, 456, 454, 452, 450],
    ] {
        assert_eq!(
            page.rows().iter().map(|row| row.key).collect::<Vec<_>>(),
            expected
        );
        assert!(page.rows().iter().all(|row| row.blockers == [501, 502]));
        let (_, progress, _) = page.into_parts();
        let Some(boundary) = progress.into_next() else {
            assert_eq!(expected.len(), 6);
            return;
        };
        assert_eq!(expected.len(), 10, "the residual filter ends the last page");
        page = read(WorthQueryApplicationRootWindow::after(boundary, width))
            .into_root_window_page()
            .unwrap();
    }
    panic!("the root filter should exhaust the final page");
}
