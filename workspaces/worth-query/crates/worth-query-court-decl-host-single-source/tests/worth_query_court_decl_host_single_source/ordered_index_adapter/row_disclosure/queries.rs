//! One row ability on three installed one-shot query shapes.
use super::super::{queries::*, ranked_titles::RankedTitles, schema::*};
use super::row_ability;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::{
    application_query::*, application_schema::*, worth_query_application_query,
    worth_query_query_binding, worth_query_structured_value_binding,
};

pub struct ReadDisclosedTasks(String);
pub struct ReadDisclosedTask {
    pub key: u64,
}
pub struct SearchDisclosedTasks {
    workspace: String,
    term: String,
}

impl ReadDisclosedTasks {
    pub fn main() -> Self {
        Self("main".into())
    }
}

impl SearchDisclosedTasks {
    pub fn term() -> Self {
        Self {
            workspace: "main".into(),
            term: "term".into(),
        }
    }

    pub(super) fn top_three(term: &str) -> Self {
        Self {
            term: format!("top-three:{term}"),
            ..Self::term()
        }
    }
}

worth_query_application_query!(pub Listing for DaymarkSchema,
    identity "ordered-index-adapter.disclosed-listing.v1", parameters ParamsBinding, result TaskRowBinding,
    scope Workspace => "Workspace", name "disclosed_listing");
worth_query_application_query!(pub Direct for DaymarkSchema,
    identity "ordered-index-adapter.disclosed-direct.v1", parameters ParamsBinding, result TaskRowBinding,
    scope TaskItem => "TaskItem", name "disclosed_direct");
worth_query_application_query!(pub Search for DaymarkSchema,
    identity "ordered-index-adapter.disclosed-search.v1", parameters ParamsBinding, result TaskRowBinding,
    scope Workspace => "Workspace", name "disclosed_search");

worth_query_structured_value_binding!(pub ListingInput for ReadDisclosedTasks { identity: "ordered-index-adapter.disclosed-listing-input.v1" });
worth_query_structured_value_binding!(pub DirectInput for ReadDisclosedTask { identity: "ordered-index-adapter.disclosed-direct-input.v1" });
worth_query_structured_value_binding!(pub SearchInput for SearchDisclosedTasks { identity: "ordered-index-adapter.disclosed-search-input.v1" });

worth_query_query_binding!(pub ListingBinding for ReadDisclosedTasks, schema DaymarkSchema,
    identity "ordered-index-adapter.disclosed-listing-binding.v1", input ListingInput,
    query Listing, parameters ParamsBinding => |_| ApplicationQueryParameterSet::new(),
    result TaskRowBinding, principal PrincipalBinding, mapping ExternalMapping, principal_entity Principal,
    principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope WorkspaceKeyField, field select_field::<_, _, _, String, _, _>(Daymark, Workspace, WorkspaceFacts, "WorkspaceKey"),
    value listing_workspace, limits results 64);

worth_query_query_binding!(pub DirectBinding for ReadDisclosedTask, schema DaymarkSchema,
    identity "ordered-index-adapter.disclosed-direct-binding.v1", input DirectInput,
    query Direct, parameters ParamsBinding => |_| ApplicationQueryParameterSet::new(),
    result TaskRowBinding, principal PrincipalBinding, mapping ExternalMapping, principal_entity Principal,
    principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope TaskKeyField, field select_field::<_, _, _, u64, _, _>(Daymark, TaskItem, TaskFacts, "TaskKey"),
    value task_scope, limits results 1);

worth_query_query_binding!(pub SearchBinding for SearchDisclosedTasks, schema DaymarkSchema,
    identity "ordered-index-adapter.disclosed-search-binding.v1", input SearchInput,
    query Search, parameters ParamsBinding => |input: &SearchDisclosedTasks| ApplicationQueryParameterSet::new().bind(term(), input.term.clone()).unwrap(),
    result TaskRowBinding, principal PrincipalBinding, mapping ExternalMapping, principal_entity Principal,
    principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope WorkspaceKeyField, field select_field::<_, _, _, String, _, _>(Daymark, Workspace, WorkspaceFacts, "WorkspaceKey"),
    value search_workspace, limits results 3);

fn listing_workspace(input: ReadDisclosedTasks) -> String {
    input.0
}
fn task_scope(input: ReadDisclosedTask) -> u64 {
    input.key
}
fn search_workspace(input: SearchDisclosedTasks) -> String {
    input.workspace
}

pub struct Term;
fn term() -> ApplicationQueryParameterRef<Search, Term, StringApplicationValueBinding> {
    ApplicationQueryParameterRef::from_query_identifier("term")
}

pub(super) fn listing(
) -> ApplicationQueryDefinitionBuilder<DaymarkSchema, Listing, Params, TaskRow, Workspace> {
    base_query(
        Listing::reference(),
        ApplicationQueryLaneEligibility::one_shot(),
    )
    .disclose_rows_by(row_ability())
    .root_path(
        ApplicationQueryRootPath::from(Workspace::reference()).forward(ContainsTask::reference()),
    )
    .order_by(task_key(), ApplicationQueryOrderingDirection::Ascending)
}

pub(super) fn direct(
) -> ApplicationQueryDefinitionBuilder<DaymarkSchema, Direct, Params, TaskRow, TaskItem> {
    ApplicationQueryDefinitionBuilder::declare(Direct::reference())
        .root(TaskItem::reference())
        .scope(TaskItem::reference())
        .result_shape(
            ApplicationQueryResultShapeBuilder::<
                DaymarkSchema,
                Direct,
                TaskItem,
                TaskRow,
                TaskRowBinding,
            >::new(TaskItem::reference())
            .field(task_key())
            .field(task_title())
            .field(start_min())
            .field(end_min())
            .build(),
        )
        .cardinality(ApplicationQueryCardinality::OptionalOne)
        .disclosure(ApplicationQueryDisclosureContract::public())
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
        .lanes(ApplicationQueryLaneEligibility::one_shot())
        .public()
        .disclose_rows_by(row_ability())
}

pub(super) fn search(
) -> ApplicationQueryDefinitionBuilder<DaymarkSchema, Search, Params, TaskRow, Workspace> {
    base_query(
        Search::reference(),
        ApplicationQueryLaneEligibility::one_shot(),
    )
    .disclose_rows_by(row_ability())
    .managed_index(RankedTitles::reference(), term())
}
