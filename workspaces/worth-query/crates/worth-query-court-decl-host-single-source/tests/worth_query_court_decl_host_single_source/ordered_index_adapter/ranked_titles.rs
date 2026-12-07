//! Decl+Host exercises the installed posting adapter through real Source mutations.
use super::queries::{
    public_query_shape, task_key, task_title, Params, ParamsBinding, TaskRow, TaskRowBinding,
};
use super::schema::*;
use worth_query_decl::facade::application_query::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::{
    application_schema::*, worth_query_application_query, worth_query_query_binding,
    worth_query_structured_value_binding,
};
use worth_query_host::facade::{application_entry::*, ordered_index::*, primary_graph::*};

pub struct RankedTitles;
impl ApplicationManagedIndexBinding<DaymarkSchema> for RankedTitles {
    type SourceBinding = RankedSourceBinding;
    type ProbeBinding = StringApplicationValueBinding;
    type Entity = TaskItem;
    const NAME: &'static str = "ranked_titles";
    const PROVIDER: &'static str = "ordered-index-adapter.ranked-titles.v1";
    const PROVIDER_VERSION: u32 = 1;
    const MAINTENANCE: ApplicationManagedIndexMaintenance =
        ApplicationManagedIndexMaintenance::Native {
            cold: ApplicationManagedIndexColdSource::AdmitRebuild,
        };
}

worth_query_application_query!(pub RankedSourceQuery for DaymarkSchema,
    identity "ordered-index-adapter.ranked-source-query.v1", parameters ParamsBinding, result TaskRowBinding,
    scope Workspace => "Workspace", name "daymark_authorized_ranked_source");

pub struct RankedSourceInput {
    pub(super) workspace: String,
}
worth_query_structured_value_binding!(pub RankedSourceInputBinding for RankedSourceInput {
    identity: "ordered-index-adapter.ranked-source-input.v1"
});
worth_query_query_binding!(pub RankedSourceBinding for RankedSourceInput, schema DaymarkSchema,
    identity "ordered-index-adapter.ranked-source-binding.v1", input RankedSourceInputBinding,
    query RankedSourceQuery, parameters ParamsBinding => |_| ApplicationQueryParameterSet::new(),
    result TaskRowBinding, principal PrincipalBinding, mapping ExternalMapping, principal_entity Principal,
    principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope WorkspaceKeyField, field select_field::<_, _, _, String, _, _>(Daymark, Workspace, WorkspaceFacts, "WorkspaceKey"),
    value ranked_source_workspace, limits results 128);

fn ranked_source_workspace(input: RankedSourceInput) -> String {
    input.workspace
}

pub(super) fn source_query(
) -> ApplicationQueryDefinitionBuilder<DaymarkSchema, RankedSourceQuery, Params, TaskRow, Workspace>
{
    public_query_shape(RankedSourceQuery::reference())
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
        .lanes(ApplicationQueryLaneEligibility::one_shot())
        .requires_ability(super::authorization::workspace_editor_ability())
        .root_path(
            ApplicationQueryRootPath::from(Workspace::reference())
                .forward(ContainsTask::reference()),
        )
        .order_by(task_key(), ApplicationQueryOrderingDirection::Ascending)
}

pub struct FindRankedTitles {
    pub(super) workspace: String,
    pub(super) term: String,
}

pub struct TermSlot;
fn term() -> ApplicationQueryParameterRef<RankedTitlesQuery, TermSlot, StringApplicationValueBinding>
{
    ApplicationQueryParameterRef::from_query_identifier("term")
}

worth_query_application_query!(pub RankedTitlesQuery for DaymarkSchema,
    identity "ordered-index-adapter.find-ranked-titles.v1", parameters ParamsBinding, result TaskRowBinding,
    scope Workspace => "Workspace", name "daymark_find_ranked_titles");
worth_query_structured_value_binding!(pub FindRankedTitlesInput for FindRankedTitles { identity: "ordered-index-adapter.find-ranked-titles-input.v1" });
worth_query_query_binding!(pub RankedTitlesBinding for FindRankedTitles, schema DaymarkSchema,
    identity "ordered-index-adapter.ranked-titles-binding.v1", input FindRankedTitlesInput,
    query RankedTitlesQuery, parameters ParamsBinding => |input: &FindRankedTitles| ApplicationQueryParameterSet::new().bind(term(), input.term.clone()).unwrap(),
    result TaskRowBinding, principal PrincipalBinding, mapping ExternalMapping, principal_entity Principal,
    principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope WorkspaceKeyField, field select_field::<_, _, _, String, _, _>(Daymark, Workspace, WorkspaceFacts, "WorkspaceKey"), value scope_workspace, limits results 64);

fn scope_workspace(input: FindRankedTitles) -> String {
    input.workspace
}

pub(super) fn query(
) -> ApplicationQueryDefinitionBuilder<DaymarkSchema, RankedTitlesQuery, Params, TaskRow, Workspace>
{
    public_query_shape(RankedTitlesQuery::reference())
        .basis_support(ApplicationQueryBasisSupport::current_only())
        .lanes(ApplicationQueryLaneEligibility::one_shot())
        .public()
        .managed_index(RankedTitles::reference(), term())
        .order_by(task_key(), ApplicationQueryOrderingDirection::Ascending)
}

/// Each title word is a ranked term. With `trigrams`, every three-byte window
/// of the title is also posted under `tri:`, a grep probe that leaves BM25
/// document length (the word count) unchanged.
pub(super) struct TitleTerms {
    pub(super) emissions: Option<std::sync::Arc<std::sync::atomic::AtomicUsize>>,
    pub(super) trigrams: bool,
}

impl WorthQueryMultikeyIndexDomain<DaymarkSchema, RankedTitles> for TitleTerms {
    type Key = String;
    type Denial = std::convert::Infallible;
    const IDENTITY: &'static str = RankedTitles::PROVIDER;
    const VERSION: u32 = RankedTitles::PROVIDER_VERSION;

    fn emit_row_postings(
        &self,
        row: WorthQueryManagedIndexSourceRow<'_, DaymarkSchema, RankedTitles>,
        control: &WorthQueryManagedIndexControl<'_>,
    ) -> Result<
        WorthQueryMultikeyRowEmission<String>,
        WorthQueryManagedIndexProviderStop<Self::Denial>,
    > {
        if let Some(emissions) = &self.emissions {
            emissions.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        row.with_text(task_title(), |title| {
            let mut terms: Vec<_> = title
                .split_ascii_whitespace()
                .map(|word| (word.to_owned(), 1))
                .collect();
            let doc_len = terms.len() as u64;
            if self.trigrams {
                let mut windows = title
                    .as_bytes()
                    .windows(3)
                    .filter_map(|window| std::str::from_utf8(window).ok())
                    .map(|window| format!("tri:{window}"))
                    .collect::<Vec<_>>();
                windows.sort_unstable();
                windows.dedup();
                terms.extend(windows.into_iter().map(|window| (window, 1)));
            }
            WorthQueryMultikeyRowEmission {
                doc_len,
                postings: terms,
            }
        })
        .map_err(|cause| match cause {
            WorthQueryManagedIndexTextReadDenial::Projection(cause) => control
                .refuse(WorthQueryManagedIndexStop::Projection(cause))
                .into(),
            WorthQueryManagedIndexTextReadDenial::Controlled(cause) => cause.into(),
        })
    }

    fn extract_probe(
        &self,
        probe: &String,
        control: &WorthQueryManagedIndexControl<'_>,
    ) -> Result<WorthQueryMultikeyProbe<String>, WorthQueryManagedIndexProviderStop<Self::Denial>>
    {
        control.checkpoint(1)?;
        if let Some(term) = probe.strip_prefix("posting:") {
            return Ok(WorthQueryMultikeyProbe::Exact(term.to_owned()));
        }
        let (term, k) = probe
            .strip_prefix("top-three:")
            .map_or((probe.as_str(), 1), |term| (term, 3));
        Ok(WorthQueryMultikeyProbe::TopK {
            keys: vec![term.to_owned()],
            k,
        })
    }
}

#[test]
fn parent_query_preserves_bm25_relevance_ahead_of_declared_key_order() {
    use super::{keys, seed_workspace, Configuration, Home};
    use worth_query_host::facade::{application_installation::ApplicationBuildIdentity, WorthQueryHomeConfig};
    use worth_query_testkit_document_retention::facade::document_retention_model::operator_identity::{
        authenticate_operator, request_scope,
    };

    let seed = [
        (1, "term filler filler filler filler", 10, 20),
        (9, "term term term", 10, 20),
        (7, "term term filler", 10, 20),
    ];
    let config = WorthQueryHomeConfig::new(
        ApplicationBuildIdentity::parse("7b7b7b7b-7b7b-7b7b-7b7b-7b7b7b7b7b7b").unwrap(),
        (Configuration::default(),),
    )
    .with_initial_state(move |_, graph, installed| seed_workspace(graph, installed, &seed));
    let home = Home::open_memory(config).unwrap();
    let scope = request_scope();
    let session = home.session(authenticate_operator(
        home.runtime().installed_schema(),
        &scope,
    ));
    let request = session.request(&scope);
    let input = |term: &str| FindRankedTitles {
        workspace: "main".into(),
        term: term.into(),
    };
    let index = request
        .query(input("term"))
        .open_index::<RankedTitles>()
        .unwrap();
    request.query(input("term")).rebuild_index(&index).unwrap();

    let results = |probe| keys(&session.query(input(probe)).unwrap());
    assert_eq!(results("posting:term"), [1, 7, 9]);
    assert_eq!(results("top-three:term"), [9, 7, 1]);
}

#[test]
fn installed_ranking_tracks_source_insert_rename_and_delete() {
    use super::{create_task, delete_task, install, keys, rename_task};
    use worth_query_testkit_document_retention::facade::document_retention_model::operator_identity::{
        authenticate_operator, request_scope,
    };

    let seed = [
        (1, "term term term", 10, 20),
        (2, "term filler filler filler filler", 10, 20),
        (3, "unrelated", 10, 20),
    ];
    let host = install(&seed, None, None);
    let scope = request_scope();
    let principal = authenticate_operator(host.installed_schema(), &scope);
    let request = host.runtime().request(&principal, &scope);
    let input = || FindRankedTitles {
        workspace: "main".into(),
        term: "term".into(),
    };
    let index = request.query(input()).open_index::<RankedTitles>().unwrap();
    request.query(input()).rebuild_index(&index).unwrap();

    let winner = || keys(request.query(input()).execute().unwrap().rows());
    assert_eq!(winner(), [1]);
    rename_task(&host, 1, "different", 1);
    assert_eq!(winner(), [2]);
    create_task(&host, 4, "term term", 10, 20, 2);
    assert_eq!(winner(), [4]);
    delete_task(&host, 4, 3);
    assert_eq!(winner(), [2]);

    for (key, idempotency) in [(1, 4), (2, 5), (3, 6)] {
        delete_task(&host, key, idempotency);
    }
    assert!(winner().is_empty());
    create_task(&host, 5, "term", 10, 20, 7);
    assert_eq!(winner(), [5]);
}
