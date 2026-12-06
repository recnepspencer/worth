//! A single embedded notebook using the program-typed Home on both media.
mod authoring_refusal;
mod priority_rule;
mod readings;
mod record_upsert;
mod schema;
mod wrapped_configuration;

use std::{convert::Infallible, path::Path, time::Duration};

use worth_query_decl::facade::{
    application_program::*,
    application_query::{ApplicationQueryDisclosureContract, ApplicationQueryInspectionDefinition},
    authentication::*,
    worth_query_authentication_audience, worth_query_authentication_method,
    worth_query_principal_issuer,
};
use worth_query_host::facade::{
    admission::authenticated_principal::*,
    application_entry::{
        WorthQueryApplicationRequestMutationDenial as MutationDenial,
        WorthQueryApplicationRequestQueryDenial as QueryDenial,
        WorthQueryEditEnvelopeOutcome as BatchOutcome, WorthQueryEditStageToken,
    },
    application_installation::ApplicationBuildIdentity,
    primary_graph::{
        WorthQueryApplicationPrincipalKey, WorthQueryEntityResolutionDenialKind,
        WorthQueryEntityResolutionRefusalKind, WorthQueryOperationAuthorizationDenialKind,
        WorthQueryOperationAuthorizationRefusalKind, WorthQueryOperationBodyDenial,
    },
    worth_query_home_program, WorthQueryHomeCloseOptions, WorthQuerySessionRunDenial,
};
use worth_query_host::{Home, HomeConfig, Session};

use self::{priority_rule::NonzeroPriority, schema::*};
use crate::test_directory::TestDirectory;

worth_query_authentication_method!(NotebookMethod);
worth_query_authentication_audience!(NotebookAudience);
worth_query_principal_issuer!(NotebookIssuer);

fixture_owner_authorization!(EditorAccess for NotebookSchema in Records, Editor
    where EditorRow::COL.id => 1; AddOp, UpdateOp, RemoveOp,
        record_upsert::SaveNoteOp, record_upsert::InitializeNoteOp,
);

worth_query_home_program! {
    pub program Notebook for NotebookSchema {
        owner: "notebook",
        identity: "notebook.v1",
        members: [Records, EditorBinding, EditorAccess],
        rules: ApplicationRuleList<ApplicationRuleAt<
            ApplicationLocalRuleRef<NotebookSchema, Notes, NonzeroPriority>,
            ApplicationCommitBoundary,
        >, ApplicationRuleLeaf>,
        feature: Notes {
            schema: |schema| {
                schema.application_query_inspection(
                    ApplicationQueryInspectionDefinition::<NotebookSchema, ReadNoteBinding>::new(
                        ApplicationQueryDisclosureContract::public(),
                    ).unwrap(),
                )
            };
            query(ReadNoteBinding) { definition: ReadNoteQuery::definition(); };
            reading(readings::Priority) { value: readings::Priority; };
            reading_ref(readings::PriorityTwice) { value: readings::PriorityTwice; };
            action save_note(record_upsert::SaveNoteBinding, record_upsert::SaveNoteDelivery, record_upsert::SaveNoteHandler) {};
            action initialize_note(record_upsert::InitializeNoteBinding, record_upsert::InitializeNoteDelivery, record_upsert::InitializeNoteHandler) {};
            body_action(AddBinding, Added) {
                operation: AddOp::reference().typed_body().in_scope(Editor::reference())
                    .create_in_scope(Note::reference(), "note")
                    .initialize_input(NoteRow::COL.id, Add::id_input())
                    .initialize_input(NoteRow::COL.priority, Add::priority_input())
                    .finish_pure_definition();
            };
            body_action(UpdateBinding, Updated) {
                operation: UpdateOp::reference().typed_body()
                    .expect_input(NoteRow::COL.priority, Update::previous_input())
                    .assign_input(NoteRow::COL.priority, Update::priority_input())
                    .finish_pure_definition();
            };
            body_action(RemoveBinding, Removed) {
                operation: RemoveOp::reference().typed_body()
                    .delete(Note::reference()).finish_pure_definition();
            };
            body_action(PrioritizeFirstBinding, PrioritizeFirstDelivery) {
                operation: PrioritizeFirstOp::reference().typed_body()
                    .assign_input(NoteRow::COL.priority, PrioritizeFirst::priority_input())
                    .finish_pure_definition();
            };
            body_action(PrioritizeSecondBinding, PrioritizeSecondDelivery) {
                operation: PrioritizeSecondOp::reference().typed_body()
                    .assign_input(NoteRow::COL.priority, PrioritizeSecond::priority_input())
                    .finish_pure_definition();
            };
            invariant(NonzeroPriority) {
                definition: priority_rule::definition();
                rule: priority_rule::resolve;
            };
        },
        installable: {
            fn branch_authorization() -> Option<worth_query_host::facade::branches::BranchAuthorization<Self::Schema>> {
                let ability = worth_query_decl::facade::application_schema::ApplicationAbilityRef::<NotebookSchema, EditorAccess, Editor>::from_schema_identifiers(
                    "RunFixtureOperations", "Editor",
                );
                let question = worth_query_host::facade::eligibility::WorthQueryEligibilityQuestion::new(
                    Desktop, ability, EditorRow::COL.id, 1,
                );
                Some(worth_query_host::facade::branches::BranchAuthorization::reading(question))
            }
        },
    }
}

fn identity(user: &str) -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(NotebookIssuer, user).unwrap()
}

fn open(directory: Option<&Path>) -> Home<Notebook> {
    let build = ApplicationBuildIdentity::parse("00000000-1000-4000-8000-000000000019").unwrap();
    let config = HomeConfig::desktop_default(build).with_initial_state(|_, graph, installed| {
        let binding = installed
            .principal_binding(EditorBinding::reference())
            .unwrap();
        for (user, id) in [("editor", 1_u64), ("reader", 2)] {
            graph.bind_principal(
                &binding,
                WorthQueryApplicationPrincipalKey::new(user).unwrap(),
                id,
                identity(user),
                WorthQueryPrincipalMappingStatus::Enabled,
            )?;
        }
        Ok(())
    });
    match directory {
        Some(path) => Home::open_directory(path, config),
        None => Home::open_memory(config),
    }
    .expect("the notebook Home opens")
}

fn session<'home>(home: &'home Home<Notebook>, user: &str) -> Session<'home, Notebook> {
    let principal = WorthQueryLocalProcessPrincipal::new(
        identity(user),
        NotebookAudience,
        NotebookMethod,
        Duration::from_secs(60),
    )
    .unwrap();
    home.local_session(principal, &WorthQueryAdmissionClock::system())
        .unwrap()
}

fn priority(session: &Session<'_, Notebook>, id: u64) -> u64 {
    session.query(ReadNote { id }).unwrap()[0].priority
}

type UpdateStage = WorthQueryEditStageToken<(), WorthQueryOperationBodyDenial>;

fn ordered(
    session: &Session<'_, Notebook>,
    batch: u64,
    second_previous: u64,
) -> (BatchOutcome, UpdateStage) {
    let mut second = None;
    let outcome = session
        .batch()
        .ordered()
        .run(batch, |stages| {
            stages.push_stage::<ApplicationNoOutputGraph, _>(Update {
                id: 11,
                previous: 1,
                priority: 3,
            });
            second = Some(stages.push_stage::<ApplicationNoOutputGraph, _>(Update {
                id: 12,
                previous: second_previous,
                priority: 4,
            }));
            Ok::<(), Infallible>(())
        })
        .expect("batch execution")
        .expect("batch authoring");
    (outcome, second.expect("second update authored"))
}

fn edit_notebook(home: &Home<Notebook>) {
    let editor = session(home, "editor");
    for (id, priority) in [(11, 1), (12, 2), (13, 6)] {
        editor
            .run(Add {
                editor: 1,
                id,
                priority,
            })
            .expect("note created");
    }
    let (refusal, second) = ordered(&editor, 1, 99);
    let BatchOutcome::DomainDenied(refusal) = refusal else {
        panic!("the second stage must refuse: {refusal:?}");
    };
    assert!(matches!(
        refusal.into_stage_denial(second).unwrap(),
        WorthQueryOperationBodyDenial::SourceMismatch { .. }
    ));
    assert_eq!((priority(&editor, 11), priority(&editor, 12)), (1, 2));

    let BatchOutcome::Committed(committed) = ordered(&editor, 2, 2).0 else {
        panic!("both stages must commit in one envelope");
    };
    assert_eq!(committed.stage_count(), 2);
    assert_eq!((priority(&editor, 11), priority(&editor, 12)), (3, 4));

    let invalid = editor
        .run(Update {
            id: 12,
            previous: 4,
            priority: 0,
        })
        .unwrap_err();
    assert_eq!(
        invalid.domain_refusal().unwrap().code(),
        "notebook.zero_priority"
    );
    assert_eq!(priority(&editor, 12), 4);

    let reader = session(home, "reader");
    let refused = reader.run(Remove { id: 13 }).unwrap_err();
    assert!(
        matches!(
            &refused,
            WorthQuerySessionRunDenial::Request(request_denial) if matches!(request_denial.as_ref(), MutationDenial::Authorization(denial) if denial.kind() == WorthQueryOperationAuthorizationDenialKind::Refused(
                WorthQueryOperationAuthorizationRefusalKind::PermissionDenied
            ))
        ),
        "{refused:?}"
    );
    assert_eq!(priority(&editor, 13), 6);
    editor.run(Remove { id: 13 }).expect("note deleted");
    assert_edits(&editor);
}

fn assert_edits(editor: &Session<'_, Notebook>) {
    assert_eq!((priority(editor, 11), priority(editor, 12)), (3, 4));
    let absent = editor.query(ReadNote { id: 13 }).unwrap_err();
    assert!(matches!(
        absent,
        QueryDenial::ScopeResolution(cause)
            if cause.kind() == WorthQueryEntityResolutionDenialKind::Refused(
                WorthQueryEntityResolutionRefusalKind::UnknownEntity
            )
    ));
}

fn close(home: Home<Notebook>) {
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap()
        .reclaim();
}

#[test]
fn memory_home_commits_typed_edits_and_rolls_back_a_refused_batch() {
    let home = open(None);
    edit_notebook(&home);
    close(home);
}

#[test]
fn grouped_actions_run_with_default_companions_and_distinct_scopes() {
    let home = open(None);
    let editor = session(&home, "editor");
    for id in [FIRST_NOTE, SECOND_NOTE] {
        editor
            .run(Add {
                editor: 1,
                id,
                priority: 1,
            })
            .unwrap();
    }

    editor.run(PrioritizeFirst { priority: 5 }).unwrap();
    assert_eq!(priority(&editor, FIRST_NOTE), 5);
    assert_eq!(priority(&editor, SECOND_NOTE), 1);

    editor.run(PrioritizeSecond { priority: 9 }).unwrap();
    assert_eq!(priority(&editor, FIRST_NOTE), 5);
    assert_eq!(priority(&editor, SECOND_NOTE), 9);
    close(home);
}

#[test]
fn directory_home_recovers_only_committed_edits_after_close() {
    let directory = TestDirectory::new("embedded-notebook");
    let home = open(Some(directory.path()));
    edit_notebook(&home);
    close(home);
    let reopened = open(Some(directory.path()));
    let editor = session(&reopened, "editor");
    assert_edits(&editor);
    assert!(matches!(
        ordered(&editor, 2, 2).0,
        BatchOutcome::AlreadyCommitted(_) | BatchOutcome::RecoveredCommitted(_)
    ));
    close(reopened);
}
