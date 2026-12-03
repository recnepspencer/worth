//! An elapsed deadline is authoritative after a wall-clock rollback and a Home reopen.

use super::*;
use worth_query_host::facade::{
    primary_graph::WorthQueryApplicationAttemptDenialKind,
    runtime::time::system_time_sampler,
};

#[test]
fn back_latches_the_deadline_across_a_wall_clock_rollback_and_directory_reopen() {
    let location = Location::Directory(super::super::super::fixture::location());
    let start = system_time_sampler().wall().unwrap().unix_nanos();
    let trusted = std::sync::Arc::new(ControlledTime::at_unix_nanos(start));
    let (home, authentication) = open(&location, &trusted);
    let (operator, _) = principals(&home);
    let session = home.session(&operator);
    let duration = Duration::from_secs(60);
    let limits = definition_limits().with_total_deadline(duration).unwrap();
    let (definition, _) = definition::unsigned_with_limits(limits);
    let definition = session_requests::publish_definition(&home, &session, definition, 3101);
    let (instance, discovery) = session_requests::start(&home, &session, definition, 3102);

    trusted.advance(duration);
    let scope = session.fresh_scope();
    let back = session.request(&scope).on_branch(instance.branch())
        .mutate(WorkflowAdvanceIntent {
            input: WorkflowAdvanceInput { document_identity: DOCUMENT_IDENTITY.to_owned() },
        })
        .without_source()
        .idempotency(&3103)
        .prepare_workflow_navigate_back(
            home.workflow_vocabulary::<GovernedDocumentWorkflow>().unwrap(),
            instance.clone(),
        ).unwrap().execute();
    assert!(matches!(back, Err(WorkflowProgressOutcome::PreparationDenied(denial))
        if denial.kind() == WorthQueryApplicationAttemptDenialKind::WorkflowInstanceDeadlineElapsed));

    trusted.set_wall_unix_nanos(start);
    assert!(matches!(
        session_requests::advance(&home, &session, instance, 3104),
        WorkflowProgressOutcome::PreparationDenied(denial)
          if denial.kind() == WorthQueryApplicationAttemptDenialKind::WorkflowInstanceDeadlineElapsed
    ));
    drop(session);
    drop(authentication);
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT).unwrap().reclaim();

    let (reopened, authentication) = open(&location, &trusted);
    assert_eq!(reopened.open_disposition(), WorthQueryHomeOpenDisposition::Opened);
    let (_, reviewer) = principals(&reopened);
    let session = reopened.session(&reviewer);
    let after = frontier_at(
        &session.pin_snapshot().unwrap(),
        reopened.workflow_vocabulary::<GovernedDocumentWorkflow>().unwrap(),
        &discovery,
    );
    assert_eq!(after.state, WorthQueryWorkflowObservedState::DeadlineElapsed);
    assert_eq!(after.history, 0, "an unrouted deadline writes no business transition");
    drop(session);
    drop(authentication);
    reopened.close_with(WorthQueryHomeCloseOptions::DEFAULT).unwrap().reclaim();
}
