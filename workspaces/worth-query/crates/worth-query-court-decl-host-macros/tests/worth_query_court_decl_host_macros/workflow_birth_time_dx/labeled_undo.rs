use std::{path::PathBuf, sync::Arc};

use worth_query_host::{
    facade::{
        application_entry::{WorkflowProgressOutcome, WorthQueryApplicationRequestQueryDenial},
        primary_graph::{
            WorthQueryEntityResolutionDenialKind, WorthQueryEntityResolutionRefusalKind,
        },
        runtime::time::{system_time_sampler, ControlledTime},
        WorthQueryOwnedSessionDenial, WorthQuerySessionRunDenial,
        WorthQuerySessionWorkflowBirthDenial, DEFAULT_HOST_EXECUTION_POLICY,
    },
    Home, Session,
};

use super::{
    creator::{CreatedRequest, OpenRequest},
    program::{outsider, owner, BirthProgram},
    schema::ReadRequest,
    session_approval::{advance, birth_and_propose, instance, open, publish},
    subject_lookup::subject,
    workflow::RequestWorkflow,
    COMPANY,
};

fn undo_owner(home: &Home<BirthProgram>) -> Session<'_, BirthProgram> {
    home.session(owner(home.installed_schema()).principal)
}

#[test]
fn labeled_birth_redoes_after_a_cold_reopen_without_ghost_instances() {
    let nonce = system_time_sampler().wall().unwrap().unix_nanos();
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "labeled-workflow-birth-{}-{nonce}",
        std::process::id(),
    ));
    let clock = Arc::new(ControlledTime::at_unix_secs(1_800_000_000));
    let home = open(clock.clone(), Some(&path));
    let session = undo_owner(&home);
    let definition = publish(&home, &session);
    let parent = session.pin_snapshot().unwrap().selected_commit().ordinal();
    let intent = OpenRequest {
        company: COMPANY.to_owned(),
        request: 701,
    };
    let read = ReadRequest {
        request: intent.request,
    };
    let birth = session
        .with_step_label("Create PO")
        .unwrap()
        .workflows()
        .enroll_birth::<RequestWorkflow, CreatedRequest, _>(definition.clone(), intent.clone(), &2)
        .unwrap();
    let born = birth.instance().entity_id();
    let published = birth.commit().receipt().committed_product_publication();
    assert_eq!(
        session.pin_snapshot().unwrap().selected_commit(),
        published.composite_commit()
    );
    let birth_commit = published.composite_commit().ordinal();
    drop(birth);
    let request_subject = subject(COMPANY, read.request);
    assert_eq!(instance(&session, &request_subject).entity_id(), born);

    let labeled = session.undo().cursor().unwrap();
    assert_eq!(labeled.current_label.as_deref(), Some("Create PO"));
    assert_eq!(labeled.next_undo_label.as_deref(), Some("Create PO"));
    let owned = session.clone().into_owned();
    let refused = owned
        .with_step_label("Replace existing label")
        .unwrap()
        .enroll_workflow_birth::<RequestWorkflow, CreatedRequest, _>(
            definition.clone(),
            intent.clone(),
            &2,
        );
    assert!(
        matches!(
            refused,
            Err(WorthQueryOwnedSessionDenial::Denied(
                WorthQuerySessionWorkflowBirthDenial::Run(
                    WorthQuerySessionRunDenial::AlreadyCommitted(_)
                        | WorthQuerySessionRunDenial::RecoveredCommitted(_)
                )
            ))
        ),
        "{refused:?}"
    );
    drop(refused);
    assert_eq!(session.undo().cursor().unwrap(), labeled);

    session.undo().undo(labeled.head).unwrap();
    let missing = session.query(read.clone());
    assert!(
        matches!(
            missing,
            Err(WorthQueryApplicationRequestQueryDenial::ScopeResolution(ref cause))
                if cause.kind() == WorthQueryEntityResolutionDenialKind::Refused(
                    WorthQueryEntityResolutionRefusalKind::UnknownEntity
                )
        ),
        "{missing:?}",
    );
    assert_eq!(
        session.pin_snapshot().unwrap().selected_commit().ordinal(),
        parent
    );
    drop(session);
    home.retire(DEFAULT_HOST_EXECUTION_POLICY)
        .unwrap_or_else(|refused| panic!("the test Home retires: {:?}", refused.cause()));
    assert!(matches!(
        owned
            .with_step_label("Closed Home")
            .unwrap()
            .enroll_workflow_birth::<RequestWorkflow, CreatedRequest, _>(definition, intent, &3),
        Err(WorthQueryOwnedSessionDenial::HomeClosed),
    ));

    let home = open(clock, Some(&path));
    let session = undo_owner(&home);
    let rewound = session.undo().cursor().unwrap();
    assert_eq!(rewound.next_redo_label.as_deref(), Some("Create PO"));
    assert_eq!(
        session.pin_snapshot().unwrap().selected_commit().ordinal(),
        parent
    );
    let redone = session.undo().redo(rewound.head).unwrap();
    assert_eq!(redone.cursor.current_label.as_deref(), Some("Create PO"));
    assert_eq!(
        session.pin_snapshot().unwrap().selected_commit().ordinal(),
        birth_commit
    );
    assert_eq!(session.query(read).unwrap()[0].id, 701);
    assert_eq!(instance(&session, &request_subject).entity_id(), born);
    drop(session);
    home.retire(DEFAULT_HOST_EXECUTION_POLICY)
        .unwrap_or_else(|refused| panic!("the test Home retires: {:?}", refused.cause()));
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn owned_labeled_capability_operation_restores_the_approval_on_redo() {
    let home = open(Arc::new(ControlledTime::at_unix_secs(1_800_000_000)), None);
    let subject = subject(COMPANY, 702);
    birth_and_propose(&home, &subject);
    let author = undo_owner(&home);
    let WorkflowProgressOutcome::AwaitingOperation(required) =
        advance(&author, instance(&author, &subject), &subject, 4)
    else {
        panic!("the proposal awaits approval");
    };

    let approver = home
        .session(outsider(home.installed_schema()).principal)
        .into_owned();
    let read = ReadRequest {
        request: subject.request,
    };
    let approved = || author.query(read.clone()).unwrap()[0].approved;
    assert!(!approved());
    approver
        .with_step_label("Advance Stage")
        .unwrap()
        .try_with_session(|session| {
            session
                .workflows()
                .execute_capability_operation::<RequestWorkflow, _>(&required, subject, &5)
        })
        .unwrap();
    assert!(approved());
    let cursor = author.undo().cursor().unwrap();
    assert_eq!(cursor.current_label.as_deref(), Some("Advance Stage"));
    assert_eq!(cursor.next_undo_label.as_deref(), Some("Advance Stage"));
    let rewound = author.undo().undo(cursor.head).unwrap();
    assert!(!approved());
    assert_eq!(
        rewound.cursor.next_redo_label.as_deref(),
        Some("Advance Stage")
    );
    let redone = author.undo().redo(rewound.current_head).unwrap();
    assert_eq!(
        redone.cursor.current_label.as_deref(),
        Some("Advance Stage")
    );
    assert!(approved());
}
