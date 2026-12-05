//! A born request is approved through its program-typed Home by a second principal.
use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::Arc;

use worth_query_decl::facade::application_program::*;
use worth_query_host::{
    facade::{
        application_contribution::{
            WorthQueryAdvancementDenial, WorthQueryManagedComputationResourceDenial,
        },
        application_discovery::{
            WorthQueryWorkflowIndexRead, WorthQueryWorkflowInstanceRead,
            WorthQueryWorkflowReadExtent,
        },
        application_entry::*,
        primary_graph::{
            WorthQueryOperationAuthorizationDenialKind, WorthQueryOperationAuthorizationRefusalKind,
        },
        runtime::{
            time::{system_time_sampler, ControlledTime},
            ExecutionBudget,
        },
        WorthQuerySessionRunDenial, WorthQuerySessionWorkflowOperationDenial,
        DEFAULT_HOST_EXECUTION_POLICY,
    },
    Home, Session,
};

use super::approval::ApproveBinding;
use super::control::{Author, CompanyControl};
use super::creator::{CreatedRequest, OpenRequest};
use super::disclosure::{RequestSubject, SubjectRead};
use super::program::{config, outsider, owner, ApproveRequestAction, BirthProgram};
use super::schema::ReadRequest;
use super::subject_control::{AdvanceRequest, Review, ReviewBinding};
use super::subject_lookup::subject;
use super::workflow::{components, install_vocabulary, resources, RequestWorkflow, LINEAGE};
use super::{signing, COMPANY};

pub(super) fn open(clock: Arc<ControlledTime>, path: Option<&Path>) -> Home<BirthProgram> {
    let config = config(clock);
    let home = match path {
        Some(path) => Home::open_directory(path, config),
        None => Home::open_memory(config),
    }
    .unwrap();
    let spec = install_vocabulary(home.workflow_installation(resources()));
    let signing = signing::install(home.installed_schema());
    home.retain_workflow_spec(spec, signing.signing_owner())
        .unwrap()
}

pub(super) fn publish(
    home: &Home<BirthProgram>,
    author: &Session<'_, BirthProgram>,
) -> PublishedWorkflowDefinitionRef {
    let limits =
        ApplicationWorkflowDefinitionLimits::new(8, 16, 2, components(), 16 * 1024).unwrap();
    let mut graph =
        ApplicationWorkflowDefinitionBuilder::<RequestWorkflow>::new(LINEAGE, limits).unwrap();
    let review = graph.operation_binding::<ReviewBinding>("review").unwrap();
    let approve = graph
        .operation_binding::<ApproveBinding>("approve")
        .unwrap();
    let done = graph.terminal("done").unwrap();
    graph
        .start(&review)
        .control(
            &review,
            ApplicationWorkflowControlOutcome::Completed,
            &approve,
        )
        .control(
            &approve,
            ApplicationWorkflowControlOutcome::Completed,
            &done,
        )
        .operation_input(&review, &approve);
    let contract = home
        .retained_workflow_spec::<RequestWorkflow>()
        .unwrap()
        .bind_definition(graph.finish().unwrap().validate().unwrap())
        .unwrap();
    let scope = author.fresh_scope();
    let publication = author
        .request(&scope)
        .mutate(Author(CompanyControl {
            company: COMPANY.to_owned(),
        }))
        .without_source()
        .idempotency(&1)
        .prepare_workflow_publication(contract, WorkflowDefinitionExpectedPredecessor::Absent)
        .unwrap()
        .execute();
    match publication {
        WorkflowDefinitionPublicationOutcome::Published(done) => done.definition().clone(),
        other => panic!("definition publication: {other:?}"),
    }
}

pub(super) fn birth_and_propose(home: &Home<BirthProgram>, subject: &RequestSubject) {
    let caller = owner(home.installed_schema());
    let author = home.session(&caller.principal);
    let definition = publish(home, &author);
    let birth = author
        .workflows()
        .enroll_birth::<RequestWorkflow, CreatedRequest, _>(
            definition,
            OpenRequest {
                company: subject.company.clone(),
                request: subject.request,
            },
            &2,
        )
        .unwrap();
    let read = ReadRequest {
        request: subject.request,
    };
    let birth_snapshot = author
        .snapshot_at_commit(birth.commit().receipt(), NonZeroUsize::new(8).unwrap())
        .unwrap();
    assert_eq!(
        birth_snapshot.query(read.clone()).unwrap()[0].id,
        subject.request
    );
    let stranger = home.session(outsider(home.installed_schema()).principal);
    assert!(stranger.query(read).is_err());
    let scope = author.fresh_scope();
    let outcome = author
        .request(&scope)
        .mutate(Review(subject.clone()))
        .without_source()
        .idempotency(&3)
        .prepare_workflow_proposal(
            author.workflows().vocabulary::<RequestWorkflow>().unwrap(),
            birth.instance().clone(),
        )
        .unwrap()
        .execute();
    assert!(
        matches!(outcome, WorkflowProposalOutcome::Published(_)),
        "{outcome:?}"
    );
}

pub(super) fn instance(
    author: &Session<'_, BirthProgram>,
    subject: &RequestSubject,
) -> PublishedWorkflowInstanceRef {
    let scope = author.fresh_scope();
    let request = author.request(&scope);
    let basis = request.retain_current_read().unwrap();
    let target = ApplicationWorkflowDefinitionReadTarget::new(
        ApplicationWorkflowDefinitionIdentity::new(LINEAGE).unwrap(),
    );
    let page = request
        .at(&basis)
        .read_workflow_instances::<RequestWorkflow, SubjectRead>(
            author.workflows().vocabulary::<RequestWorkflow>().unwrap(),
            &target,
            subject.clone(),
            WorthQueryWorkflowReadExtent::Subject,
            2,
            WorthQueryWorkflowIndexRead::PublishedOnly,
            None,
        )
        .unwrap();
    match page.entries() {
        [WorthQueryWorkflowInstanceRead::Live { instance, .. }] => instance.clone(),
        other => panic!(
            "expected one live born instance, found {} entries",
            other.len()
        ),
    }
}

pub(super) fn advance(
    author: &Session<'_, BirthProgram>,
    instance: PublishedWorkflowInstanceRef,
    subject: &RequestSubject,
    key: u64,
) -> WorkflowProgressOutcome {
    let scope = author.fresh_scope();
    author
        .request(&scope)
        .mutate(AdvanceRequest(subject.clone()))
        .without_source()
        .idempotency(&key)
        .prepare_workflow_advance(
            author.workflows().vocabulary::<RequestWorkflow>().unwrap(),
            instance,
        )
        .unwrap()
        .execute()
}

fn approve_as_second_principal(home: &Home<BirthProgram>, subject: &RequestSubject) {
    let author = home.session(owner(home.installed_schema()).principal);
    let approver = home
        .session(outsider(home.installed_schema()).principal)
        .into_owned();
    let instance = instance(&author, subject);
    let WorkflowProgressOutcome::AwaitingOperation(required) =
        advance(&author, instance.clone(), subject, 4)
    else {
        panic!("the proposal requires the approval operation");
    };
    let refusal = author
        .workflows()
        .execute_capability_operation::<RequestWorkflow, _>(&required, subject.clone(), &5);
    assert!(
        matches!(
            &refusal,
            Err(WorthQuerySessionWorkflowOperationDenial::Run(
                WorthQuerySessionRunDenial::Request(request_denial)
            )) if matches!(request_denial.as_ref(), WorthQueryApplicationRequestMutationDenial::Authorization(denial) if denial.kind() == WorthQueryOperationAuthorizationDenialKind::Refused(
                WorthQueryOperationAuthorizationRefusalKind::WorkflowActorComparisonMismatch
            ))
        ),
        "{refusal:?}"
    );
    assert!(
        !author
            .query(ReadRequest {
                request: subject.request
            })
            .unwrap()[0]
            .approved
    );

    // The same occurrence and input are still executable by a second principal.
    let committed = approver
        .try_with_session(|session| {
            session
                .workflows()
                .execute_capability_operation::<RequestWorkflow, _>(&required, subject.clone(), &6)
        })
        .expect("a second principal with the approve grant commits");
    approver
        .with_session(|session| {
            assert_unfunded_replay(
                &session.clone().with_budget(zero_work()),
                &required,
                subject,
                committed.receipt(),
            );
        })
        .unwrap();
    assert!(
        author
            .query(ReadRequest {
                request: subject.request
            })
            .unwrap()[0]
            .approved
    );
    assert!(
        matches!(advance(&author, instance, subject, 7), WorkflowProgressOutcome::Completed(done) if done.node_path() == "done")
    );
}

#[test]
fn a_born_workflow_rejects_its_proposer_and_commits_another_principals_approval() {
    let subject = subject(COMPANY, 601);
    let clock = Arc::new(ControlledTime::at_unix_secs(1_800_000_000));
    let home = open(clock.clone(), None);
    birth_and_propose(&home, &subject);
    approve_as_second_principal(&home, &subject);
    home.close_with(DEFAULT_HOST_EXECUTION_POLICY)
        .unwrap()
        .reclaim();

    let nonce = system_time_sampler().wall().unwrap().unix_nanos();
    let path = std::env::temp_dir().join(format!(
        "worth-session-approval-{}-{nonce}",
        std::process::id()
    ));
    let home = open(clock.clone(), Some(&path));
    birth_and_propose(&home, &subject);
    home.close_with(DEFAULT_HOST_EXECUTION_POLICY)
        .unwrap()
        .reclaim();
    let home = open(clock.clone(), Some(&path));
    approve_as_second_principal(&home, &subject);
    home.close_with(DEFAULT_HOST_EXECUTION_POLICY)
        .unwrap()
        .reclaim();

    let home = open(clock, Some(&path));
    let author = home.session(owner(home.installed_schema()).principal);
    assert!(
        author
            .query(ReadRequest {
                request: subject.request
            })
            .unwrap()[0]
            .approved
    );
    drop(author);
    home.close_with(DEFAULT_HOST_EXECUTION_POLICY)
        .unwrap()
        .reclaim();
    std::fs::remove_dir_all(path).unwrap();
}

mod replay;
use replay::{assert_unfunded_replay, zero_work};

#[test]
fn a_fresh_workflow_mutation_requires_a_funded_advancement() {
    let subject = subject(COMPANY, 603);
    let home = open(Arc::new(ControlledTime::at_unix_secs(1_800_000_000)), None);
    birth_and_propose(&home, &subject);
    let author = home.session(owner(home.installed_schema()).principal);
    let WorkflowProgressOutcome::AwaitingOperation(required) =
        advance(&author, instance(&author, &subject), &subject, 4)
    else {
        panic!("the proposal requires the approval operation");
    };
    let approver = home
        .session(outsider(home.installed_schema()).principal)
        .with_budget(zero_work());
    let refusal = approver
        .workflows()
        .execute_capability_operation::<RequestWorkflow, _>(&required, subject.clone(), &5);
    assert!(
        matches!(
            &refusal,
            Err(WorthQuerySessionWorkflowOperationDenial::Run(
                WorthQuerySessionRunDenial::Request(request_denial)
            )) if matches!(request_denial.as_ref(), WorthQueryApplicationRequestMutationDenial::ExecutionRequest(
                        WorthQueryAdvancementDenial::Resource(
                            WorthQueryManagedComputationResourceDenial::WorkExhausted
                        )
                    ))
        ),
        "{refusal:?}"
    );
    approver
        .with_policy(DEFAULT_HOST_EXECUTION_POLICY)
        .workflows()
        .execute_capability_operation::<RequestWorkflow, _>(&required, subject, &5)
        .expect("the same requirement can still be executed with funding");
}

#[test]
fn the_session_retains_and_advances_the_declared_workflow_operation_owner() {
    let subject = subject(COMPANY, 602);
    let home = open(Arc::new(ControlledTime::at_unix_secs(1_800_000_000)), None);
    birth_and_propose(&home, &subject);
    let author = home.session(owner(home.installed_schema()).principal);
    let instance = instance(&author, &subject);
    let WorkflowProgressOutcome::AwaitingOperation(required) =
        advance(&author, instance, &subject, 4)
    else {
        panic!("the proposal requires the approval operation");
    };

    let reviewer = home.session(outsider(home.installed_schema()).principal);
    let workflows = reviewer.workflows();
    let scope = reviewer.fresh_scope();
    let request = reviewer.request(&scope);
    let description = request
        .mutate(subject.clone())
        .without_source()
        .idempotency_owned(5)
        .unwrap_or_else(|_| panic!("the approval description is captured"));
    let binding = description
        .for_workflow_operation(
            workflows.vocabulary::<RequestWorkflow>().unwrap(),
            &required,
        )
        .unwrap_or_else(|(_, denial)| panic!("the approval description binds: {denial:?}"));
    let operation = workflows
        .retain_operation::<_, ApproveRequestAction>(binding)
        .unwrap_or_else(|(_, denial)| panic!("the approval owner is retained: {denial:?}"));
    let completed = match operation.advance(&request) {
        WorthQueryWorkflowOperationAdvance::Completed(completed) => completed,
        WorthQueryWorkflowOperationAdvance::Refused { denial, .. } => {
            panic!("approval refused: {denial:?}")
        }
        _ => panic!("the local approval completes in one advance"),
    };
    completed
        .close(&request)
        .unwrap_or_else(|(_, denial)| panic!("approval cleanup: {denial:?}"));
    assert!(
        author
            .query(ReadRequest {
                request: subject.request
            })
            .unwrap()[0]
            .approved
    );
}
