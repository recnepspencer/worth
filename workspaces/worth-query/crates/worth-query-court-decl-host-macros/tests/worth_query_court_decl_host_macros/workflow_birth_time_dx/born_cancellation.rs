//! A request is born at its company and its instance bears on the request.
//! The instance-start capability ends it at that subject, reaching the
//! request from a company grant through the request's birth edge. Authority
//! at another company neither ends it nor learns whether it still runs.
use crate::time::controlled_at;
use worth_query_host::facade::application_entry::*;
use worth_query_host::facade::WorthQueryUserFacingRefusal;

use super::birth::birth_in;
use super::program::{outsider, owner, Caller, OTHER_COMPANY};
use super::subject_control::StartRequest;
use super::subject_lookup::subject;
use super::workflow::{open_home, publish, RequestWorkflow, WorkflowHome};
use super::{at, COMPANY};

/// Cancels `instance` as `caller`, naming the request under `company`.
fn cancel(
    home: &WorkflowHome,
    caller: &Caller,
    (company, request): (&str, u64),
    instance: &PublishedWorkflowInstanceRef,
    key: u64,
) -> Result<WorkflowInstanceCancellationOutcome, WorthQueryWorkflowInstancePreparationDenial> {
    home.primary_graph()
        .request(&caller.principal, &caller.scope)
        .mutate(StartRequest(subject(company, request)))
        .without_source()
        .idempotency(&key)
        .prepare_workflow_instance_cancellation(
            home.workflow_vocabulary::<RequestWorkflow>().unwrap(),
            instance.clone(),
        )
        .map(|prepared| prepared.execute())
}

fn cancelled(outcome: Result<WorkflowInstanceCancellationOutcome, impl std::fmt::Debug>) {
    assert!(
        matches!(
            outcome,
            Ok(WorkflowInstanceCancellationOutcome::Cancelled(_))
        ),
        "{outcome:?}"
    );
}

/// The refusal an unauthorized caller sees, as it would be shown.
fn refused(
    outcome: Result<
        WorkflowInstanceCancellationOutcome,
        WorthQueryWorkflowInstancePreparationDenial,
    >,
) -> String {
    match outcome {
        Err(WorthQueryWorkflowInstancePreparationDenial::RequestAdmission(denial)) => {
            denial.user_message().into_owned()
        }
        other => panic!("the request is refused at admission: {other:?}"),
    }
}

#[test]
fn a_born_instance_is_cancelled_by_start_authority_reaching_it_through_its_company() {
    let (home, _signing) = open_home(controlled_at(at(2026, 12, 2, 9, 0)), None);
    let caller = owner(home.primary_graph().installed_schema());
    let v1 = publish(&home, &caller, 1, None);
    let born = birth_in(&home, &v1, &caller, COMPANY, 401);
    cancelled(cancel(&home, &caller, (COMPANY, 401), &born, 40));
}

#[test]
fn authority_at_another_company_neither_cancels_a_born_instance_nor_learns_its_state() {
    let (home, _signing) = open_home(controlled_at(at(2026, 12, 2, 9, 0)), None);
    let schema = home.primary_graph().installed_schema();
    let (caller, stranger) = (owner(schema), outsider(schema));
    let v1 = publish(&home, &caller, 1, None);
    // Born at globex, where the outsider holds nothing; it holds acme only.
    let born = birth_in(&home, &v1, &caller, OTHER_COMPANY, 402);
    let at_its_company = refused(cancel(&home, &stranger, (OTHER_COMPANY, 402), &born, 41));
    let at_own_company = refused(cancel(&home, &stranger, (COMPANY, 402), &born, 42));

    // Both refusals left it running: its company still ends it.
    cancelled(cancel(&home, &caller, (OTHER_COMPANY, 402), &born, 43));
    // Once ended, the outsider is refused exactly as while it ran.
    assert_eq!(
        refused(cancel(&home, &stranger, (OTHER_COMPANY, 402), &born, 44)),
        at_its_company
    );
    assert_eq!(
        refused(cancel(&home, &stranger, (COMPANY, 402), &born, 45)),
        at_own_company
    );
}
