//! Two authenticated principals share documents through distinct Source scopes.
use super::{authorized_winner, request_scope, Home, Request};
use crate::ordered_index_adapter::{
    authorization::WorkspaceEditor,
    keys,
    ranked_titles::{FindRankedTitles, RankedTitles},
    schema::{ContainsTask, Daymark, DaymarkSchema, PrincipalBinding, Workspace, WorkspaceFacts},
    seed_workspace, Configuration,
};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::authentication::WorthQueryPrincipalMappingStatus;
use worth_query_host::facade::{
    application_entry::*, application_installation::ApplicationBuildIdentity, domain::*,
    primary_graph::*, WorthQueryHomeConfig,
};
use worth_query_testkit_document_retention::facade::document_retention_model::operator_identity::{
    authenticate_operator, authenticate_reviewer, reviewer_identity,
};

#[test]
fn ranked_reads_share_no_corpus_across_principals_with_distinct_workspace_grants() {
    let long_match = format!("term term {}", "filler ".repeat(18));
    let nonmatch = "private ".repeat(300);
    let full = [
        (1, "term"),
        (2, long_match.as_str()),
        (3, nonmatch.as_str()),
    ];
    let full_winner = authorized_winner(&full);
    let restricted_winner = authorized_winner(&full[..2]);
    assert_eq!(full_winner, [2]);
    assert_eq!(restricted_winner, [1]);

    let config = WorthQueryHomeConfig::new(
        ApplicationBuildIdentity::parse("7b7b7b7b-7b7b-7b7b-7b7b-7b7b7b7b7b7b").unwrap(),
        (Configuration::default(),),
    )
    .with_initial_state(|_, graph, installed| {
        seed_workspace(
            graph,
            installed,
            &full.map(|(key, title)| (key, title, 10, 20)),
        )?;
        seed_reviewer_scope(graph, installed)
    });
    let home = Home::open_memory(config).unwrap();
    let scope = request_scope();
    let installed = home.runtime().installed_schema();
    let operator = home.session(authenticate_operator(installed, &scope));
    let reviewer = home.session(authenticate_reviewer(installed, &scope));
    let operator = operator.request(&scope);
    let reviewer = reviewer.request(&scope);

    prepare_index(&operator, "main");
    prepare_index(&reviewer, "review");
    assert_eq!(ranked_keys(&operator, "main", "term"), full_winner);
    assert_eq!(ranked_keys(&reviewer, "review", "term"), restricted_winner);
    assert_eq!(ranked_keys(&operator, "main", "term"), full_winner);
    assert_eq!(ranked_keys(&operator, "main", "private"), [3]);
    assert!(ranked_keys(&reviewer, "review", "private").is_empty());
    assert_source_denied(&operator, "review");
    assert_source_denied(&reviewer, "main");
}

fn ranked_keys(request: &Request<'_, '_, '_>, workspace: &str, term: &str) -> Vec<u64> {
    keys(
        request
            .query(search(workspace, term))
            .execute()
            .unwrap()
            .rows(),
    )
}

fn assert_source_denied(request: &Request<'_, '_, '_>, workspace: &str) {
    let Err(denial) = request.query(search(workspace, "term")).execute() else {
        panic!("cross-workspace ranking served without the editor grant");
    };
    let WorthQueryApplicationRequestQueryDenial::ManagedIndex(denial) = denial else {
        panic!("expected a managed Source denial, got {denial:?}");
    };
    assert!(
        matches!(
            denial.cause(),
            WorthQueryManagedIndexDenialCause::QueryAdmission(cause)
                if matches!(cause.kind(), WorthQueryApplicationQueryAdmissionDenialKind::Authorization(_))
        ),
        "{denial:?}"
    );
}

fn search(workspace: &str, term: &str) -> FindRankedTitles {
    FindRankedTitles {
        workspace: workspace.into(),
        term: term.into(),
    }
}

fn prepare_index(request: &Request<'_, '_, '_>, workspace: &str) {
    let index = request
        .query(search(workspace, "term"))
        .open_index::<RankedTitles>()
        .unwrap();
    request
        .query(search(workspace, "term"))
        .rebuild_index(&index)
        .unwrap();
}

fn seed_reviewer_scope(
    graph: &mut WorthQueryPrimaryGraphBootstrap<DaymarkSchema>,
    installed: &WorthQueryInstalledApplicationSchema<DaymarkSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let reviewer = WorthQueryApplicationPrincipalKey::new("reviewer").unwrap();
    let review = || WorthQueryApplicationEntityKey::new("review").unwrap();
    graph.bind_principal(
        &installed
            .principal_binding(PrincipalBinding::reference())
            .unwrap(),
        reviewer,
        2_u64,
        reviewer_identity(),
        WorthQueryPrincipalMappingStatus::Enabled,
    )?;
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(Workspace::reference(), review()).field(
            select_field::<_, _, _, String, _, _>(
                Daymark,
                Workspace,
                WorkspaceFacts,
                "WorkspaceKey",
            ),
            "review".to_owned(),
        ),
    )?;
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        WorkspaceEditor::reference(),
        "reviewer-edits-review",
        WorthQueryApplicationEntityKey::new("reviewer").unwrap(),
        review(),
    ))?;
    for key in [1, 2] {
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            ContainsTask::reference(),
            format!("review-contains-{key}"),
            review(),
            WorthQueryApplicationEntityKey::new(format!("task-{key}")).unwrap(),
        ))?;
    }
    Ok(())
}
