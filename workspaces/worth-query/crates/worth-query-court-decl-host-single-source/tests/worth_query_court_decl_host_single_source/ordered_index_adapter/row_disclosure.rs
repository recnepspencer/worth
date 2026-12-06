//! Per-row authorization courts sharing one real provider and Source scope.
use super::{
    authorization::WorkspaceEditor,
    keys,
    ranked_titles::{FindRankedTitles, RankedTitles},
    ranked_visibility::SetTaskVisibility,
    schema::*,
    seed_workspace, Configuration, Home,
};
use std::num::NonZeroUsize;
use worth_query_decl::facade::{
    application_schema::fragment::{entity, relation, select_field, Relation},
    application_schema::*,
    authentication::WorthQueryPrincipalMappingStatus,
};
use worth_query_host::facade::{
    application_installation::ApplicationBuildIdentity, domain::*, primary_graph::*,
    WorthQueryHomeConfig,
};
use worth_query_testkit_document_retention::facade::document_retention_model::operator_identity::{
    authenticate_operator, authenticate_reviewer, authenticate_ungranted_reviewer, request_scope,
    reviewer_identity, ungranted_reviewer_identity,
};

mod managed_readiness;
mod queries;
pub(super) mod self_relation;
use queries::{ReadDisclosedTask, ReadDisclosedTasks, SearchDisclosedTasks};

pub struct RowAudienceScope;

impl Relation for RowAudienceScope {
    const NAME: &'static str = "RowAudienceScope";
    type To = Workspace;
}

impl RowAudienceScope {
    fn reference() -> ApplicationRelationRef<DaymarkSchema, Self, Principal, Workspace> {
        relation(Daymark, Principal, Self)
    }
}

struct ReadTask;
struct ReadTaskPolicy;

fn row_ability() -> ApplicationAbilityRef<DaymarkSchema, ReadTask, TaskItem> {
    ApplicationAbilityRef::from_schema_identifiers("ReadDisclosedTask", "TaskItem")
}

pub(super) fn register(
    schema: ApplicationSchemaDeclarationBuilder<DaymarkSchema>,
) -> ApplicationSchemaDeclarationBuilder<DaymarkSchema> {
    let ability = row_ability();
    let policy = ApplicationPolicyRef::<DaymarkSchema, ReadTaskPolicy>::from_schema_identifier(
        "ReadDisclosedTaskPolicy",
    );
    self_relation::register(schema)
        .policy(policy)
        .ability(ability)
        .ability_policy(
            ability,
            policy,
            [
                ApplicationAuthorizationPathBuilder::from_principal(entity(Daymark, Principal))
                    .forward(RowAudienceScope::reference())
                    .forward(ContainsTask::reference())
                    .allow(TaskItem::reference()),
            ],
        )
        .application_query(queries::listing())
        .application_query_binding::<queries::ListingBinding>()
        .application_query(queries::direct())
        .application_query_binding::<queries::DirectBinding>()
        .application_query(queries::search())
        .application_query_binding::<queries::SearchBinding>()
}

fn config() -> WorthQueryHomeConfig<'static, DaymarkSchema, super::Program> {
    audience_config(true, &[], Configuration::default())
}

fn audience_config(
    readers_have_source_read: bool,
    hidden_rows: &'static [(u64, &'static str, i64, i64)],
    configuration: Configuration,
) -> WorthQueryHomeConfig<'static, DaymarkSchema, super::Program> {
    WorthQueryHomeConfig::new(
        ApplicationBuildIdentity::parse("7b7b7b7b-7b7b-7b7b-7b7b-7b7b7b7b7b7b").unwrap(),
        (configuration,),
    )
    .with_initial_state(move |_, graph, installed| {
        let mut rows = vec![
            (1, "term term term", 10, 20),
            (8, "term filler filler", 10, 20),
            (9, "term filler filler filler filler filler", 10, 20),
        ];
        rows.extend_from_slice(hidden_rows);
        seed_workspace(graph, installed, &rows)?;
        seed_grants(graph, installed, readers_have_source_read)
    })
}

fn seed_grants(
    graph: &mut WorthQueryPrimaryGraphBootstrap<DaymarkSchema>,
    installed: &WorthQueryInstalledApplicationSchema<DaymarkSchema>,
    readers_have_source_read: bool,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    fn key<Entity>(value: &str) -> WorthQueryApplicationEntityKey<DaymarkSchema, Entity> {
        WorthQueryApplicationEntityKey::new(value).unwrap()
    }
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        RowAudienceScope::reference(),
        "operator-reads-main",
        key("operator"),
        key("main"),
    ))?;
    let bindings = installed
        .principal_binding(PrincipalBinding::reference())
        .unwrap();
    for (name, audience, id, external, rows) in [
        (
            "reader-a",
            "audience-a",
            2_u64,
            reviewer_identity(),
            &[8, 9][..],
        ),
        (
            "reader-b",
            "audience-b",
            3_u64,
            ungranted_reviewer_identity(),
            &[1][..],
        ),
    ] {
        graph.bind_principal(
            &bindings,
            WorthQueryApplicationPrincipalKey::new(name).unwrap(),
            id,
            external,
            WorthQueryPrincipalMappingStatus::Enabled,
        )?;
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Workspace::reference(), key(audience)).field(
                select_field::<_, _, _, String, _, _>(
                    Daymark,
                    Workspace,
                    WorkspaceFacts,
                    "WorkspaceKey",
                ),
                audience.to_owned(),
            ),
        )?;
        if readers_have_source_read {
            graph.bind_relation(WorthQueryApplicationRelationSeed::new(
                WorkspaceEditor::reference(),
                format!("{name}-reads-source"),
                key(name),
                key("main"),
            ))?;
        }
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            WorkspaceEditor::reference(),
            format!("operator-edits-{audience}"),
            key("operator"),
            key(audience),
        ))?;
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            RowAudienceScope::reference(),
            format!("{name}-reads-rows"),
            key(name),
            key(audience),
        ))?;
        for row in rows {
            graph.bind_relation(WorthQueryApplicationRelationSeed::new(
                ContainsTask::reference(),
                format!("{audience}-contains-{row}"),
                key(audience),
                key(&format!("task-{row}")),
            ))?;
        }
    }
    Ok(())
}

#[test]
fn memory_home_discloses_rows_before_ordering_and_ranking() {
    exercise(&Home::open_memory(config()).unwrap());
}

#[test]
fn directory_home_discloses_rows_before_ordering_and_ranking() {
    let location = std::env::temp_dir().join(format!("worth-row-audience-{}", std::process::id()));
    std::fs::create_dir(&location).unwrap();
    let directory = super::ranked_disclosure_court::RankedSourceDirectory(location);
    let home = Home::open_directory(&directory.0, config()).unwrap();
    exercise(&home);
    let lease = super::home_lease();
    home.close(&worth_execution::ExecutionRequest::leased(&lease))
        .unwrap()
        .reclaim();
}

fn exercise(home: &Home) {
    let scope = request_scope();
    let installed = home.runtime().installed_schema();
    let admin = home.session(authenticate_operator(installed, &scope));
    let a = home.session(authenticate_reviewer(installed, &scope));
    let b = home.session(authenticate_ungranted_reviewer(installed, &scope));
    let request = admin.request(&scope);
    let indexed = || FindRankedTitles {
        workspace: "main".to_owned(),
        term: "term".to_owned(),
    };
    let index = request
        .query(indexed())
        .open_index::<RankedTitles>()
        .unwrap();
    request.query(indexed()).rebuild_index(&index).unwrap();

    let first_a = a
        .query_page(ReadDisclosedTasks::main(), NonZeroUsize::MIN, None)
        .unwrap();
    assert_eq!(keys(first_a.rows()), [8]);
    assert_eq!(
        keys(
            a.query_page(
                ReadDisclosedTasks::main(),
                NonZeroUsize::MIN,
                first_a.next_cursor()
            )
            .unwrap()
            .rows()
        ),
        [9]
    );
    assert_eq!(
        keys(
            b.query_page(ReadDisclosedTasks::main(), NonZeroUsize::MIN, None)
                .unwrap()
                .rows()
        ),
        [1]
    );
    assert_eq!(
        keys(
            admin
                .query_page(ReadDisclosedTasks::main(), NonZeroUsize::MIN, None)
                .unwrap()
                .rows()
        ),
        [1]
    );
    assert_eq!(keys(&a.query(ReadDisclosedTask { key: 8 }).unwrap()), [8]);
    let hidden = a.query(ReadDisclosedTask { key: 1 }).unwrap_err();
    let absent = a.query(ReadDisclosedTask { key: 404 }).unwrap_err();
    assert!(hidden.is_not_found());
    assert_eq!(format!("{hidden:?}"), format!("{absent:?}"));

    let pin = a.pin_snapshot().unwrap();
    let before = a.query_result(SearchDisclosedTasks::term()).unwrap();
    let listing_before = a.query_result(ReadDisclosedTasks::main()).unwrap();
    assert_eq!(keys(before.rows()), [8]);
    assert_eq!(keys(&b.query(SearchDisclosedTasks::term()).unwrap()), [1]);
    assert_eq!(
        keys(&admin.query(SearchDisclosedTasks::term()).unwrap()),
        [1]
    );
    assert_eq!(
        pin.query(SearchDisclosedTasks::term()).unwrap(),
        before.rows()
    );
    assert!(before.observed_sources().is_empty());
    assert!(before.result_set_observation().is_none());
    assert_eq!(before.receipt().inspect().result_count(), 1);
    assert_eq!(
        before
            .receipt()
            .inspect()
            .read_work()
            .examined_candidate_count(),
        0
    );
    assert_eq!(before.receipt().inspect().authorization_work_units(), 0);

    admin
        .run_with_key(
            super::RenameTask {
                key: 1,
                title: "term term term term".to_owned(),
            },
            &101,
        )
        .unwrap();
    for key in 100..200 {
        admin
            .run_with_key(
                super::CreateTask {
                    workspace: "main".to_owned(),
                    key,
                    title: "term term term term term".to_owned(),
                    start_min: 10,
                    end_min: 20,
                },
                &(key + 1000),
            )
            .unwrap();
    }
    let after = a.query_result(SearchDisclosedTasks::term()).unwrap();
    let listing_after = a.query_result(ReadDisclosedTasks::main()).unwrap();
    assert_eq!(after.rows(), before.rows());
    assert_eq!(after.receipt(), before.receipt());
    assert_eq!(listing_after.rows(), listing_before.rows());
    assert_eq!(listing_after.receipt(), listing_before.receipt());
    assert_eq!(
        pin.query_result(SearchDisclosedTasks::term())
            .unwrap()
            .receipt(),
        before.receipt()
    );

    admin
        .run_with_key(
            super::RenameTask {
                key: 8,
                title: "visible edit term".to_owned(),
            },
            &102,
        )
        .unwrap();
    assert_ne!(
        a.query(SearchDisclosedTasks::term()).unwrap(),
        before.rows()
    );
    assert_eq!(
        pin.query(SearchDisclosedTasks::term()).unwrap(),
        before.rows()
    );
    admin
        .run_with_key(
            SetTaskVisibility {
                workspace: "audience-a".to_owned(),
                key: 1,
                disclosed: true,
            },
            &103,
        )
        .unwrap();
    assert_eq!(keys(&a.query(SearchDisclosedTasks::term()).unwrap()), [1]);
    assert_eq!(
        keys(&pin.query(ReadDisclosedTasks::main()).unwrap()),
        [8, 9]
    );
    assert_eq!(
        pin.query(SearchDisclosedTasks::term()).unwrap(),
        before.rows()
    );

    for (key, idem) in [(8, 104), (9, 105), (1, 106)] {
        admin
            .run_with_key(
                SetTaskVisibility {
                    workspace: "audience-a".to_owned(),
                    key,
                    disclosed: false,
                },
                &idem,
            )
            .unwrap();
    }
    assert!(a.query(ReadDisclosedTasks::main()).unwrap().is_empty());
    assert!(pin.query(ReadDisclosedTasks::main()).unwrap().is_empty());
    assert!(a.query(SearchDisclosedTasks::term()).unwrap().is_empty());
    assert!(pin.query(SearchDisclosedTasks::term()).unwrap().is_empty());
}
