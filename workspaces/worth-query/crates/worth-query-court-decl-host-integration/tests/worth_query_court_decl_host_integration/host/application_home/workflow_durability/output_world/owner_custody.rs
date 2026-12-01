//! An operation an external owner holds is settled on the branch that issued it,
//! before its workflow merges.
use super::journey::*;
use super::*;
use std::sync::Arc;
use worth_query_host::facade::branches::{
    BranchDenial, BranchName, MergeDenial, MergeOutcome, PreviewOutcome, RefSpec,
};
use worth_query_host::facade::product::WorthQueryProductBranch as Branch;
use worth_query_host::facade::runtime::ExecutionAllocationPolicy;
use worth_query_host::facade::WorthQueryApplicationHomeLocation as Location;

/// An owner that takes every notice and completes it.
struct Rail;
impl WorthQueryExternalEffectTransport for Rail {
    fn dispatch(
        &self,
        _: WorthQueryExternalDispatchRequest<'_>,
    ) -> WorthQueryExternalTransportOutcome {
        WorthQueryExternalTransportOutcome::Completed
    }
}

fn opened(location: Location) -> Home {
    let home = open_at(location);
    home.primary_graph()
        .install_external_effect_transport(Arc::new(Rail))
        .expect("one transport installs on the opened Home");
    home
}

type Preview = Result<PreviewOutcome, BranchDenial>;

fn preview(home: &Home, into: Branch, from: Branch) -> Preview {
    let scope = document::operator_identity::request_scope();
    let session = home.session(authenticate(home, &scope));
    session.branches().preview_merge(into, from)
}

/// A workflow on a branch of its own, whose one operation notifies an owner.
struct Notified {
    branch: Branch,
    instance: PublishedWorkflowInstanceRef,
    required: RequiredWorkflowOperation,
    receipt: worth_query_host::facade::primary_graph::WorthQueryApplicationCommitReceipt,
}

fn branch_of(home: &Home) -> Branch {
    let scope = document::operator_identity::request_scope();
    let session = home.session(authenticate(home, &scope));
    let branches = session.branches();
    let main = session.branch();
    let at = branches.observe(main).unwrap().revision();
    let name = BranchName::new("eco").unwrap();
    branches.create_branch(main, &name, at).unwrap().branch()
}

fn notified(home: &Home) -> Notified {
    let mut graph = ApplicationWorkflowDefinitionBuilder::<Spec>::new(
        "notices",
        document::workflow::definition_limits(),
    )
    .unwrap();
    let propose = graph
        .operation_binding::<ControlBinding>("propose")
        .unwrap();
    let notify = graph.operation_binding::<NoticeBinding>("notify").unwrap();
    let done = graph.terminal("done").unwrap();
    graph
        .start(&propose)
        .control(
            &propose,
            ApplicationWorkflowControlOutcome::Completed,
            &notify,
        )
        .control(&notify, ApplicationWorkflowControlOutcome::Completed, &done)
        .operation_input(&propose, &notify);
    let scope = document::operator_identity::request_scope();
    let principal = authenticate(home, &scope);
    let request = home.runtime().request(&principal, &scope);
    let contract = home
        .retained_workflow_spec::<Spec>()
        .unwrap()
        .bind_definition(graph.finish().unwrap().validate().unwrap())
        .unwrap();
    let published = request
        .mutate(Control(input()))
        .without_source()
        .idempotency(&501u64)
        .prepare_workflow_publication(contract, WorkflowDefinitionExpectedPredecessor::Absent)
        .unwrap()
        .execute();
    let WorkflowDefinitionPublicationOutcome::Published(definition) = published else {
        panic!("definition: {published:?}");
    };
    let branch = branch_of(home);
    let request = home.runtime().request(&principal, &scope).on_branch(branch);
    let vocabulary = || home.workflow_vocabulary::<Spec>().unwrap();
    let started = request
        .mutate(Start(input()))
        .without_source()
        .idempotency(&502u64)
        .prepare_workflow_instance_start(vocabulary(), definition.definition().held_on(branch))
        .unwrap()
        .execute();
    let WorkflowInstanceStartOutcome::Started(started) = started else {
        panic!("start: {started:?}");
    };
    let instance = started.instance().clone();
    let proposed = request
        .mutate(Control(input()))
        .without_source()
        .idempotency(&503u64)
        .prepare_workflow_proposal(vocabulary(), instance.clone())
        .unwrap()
        .execute();
    assert!(
        matches!(proposed, WorkflowProposalOutcome::Published(_)),
        "{proposed:?}"
    );
    let required = match advance(home, instance.clone(), 504) {
        WorkflowProgressOutcome::AwaitingOperation(required) => required,
        other => panic!("the notice is needed: {other:?}"),
    };
    let outcome = request
        .mutate(Notice(input()))
        .without_source()
        .idempotency(&505u64)
        .for_workflow_operation(vocabulary(), &required)
        .unwrap()
        .advanced()
        .execute_in_program(home.runtime(), ExecutionAllocationPolicy::SystemAllocation)
        .unwrap();
    let WorthQueryApplicationMutationOutcome::Committed { receipt, .. } = outcome else {
        panic!("the notice commits: {outcome:?}");
    };
    Notified {
        branch,
        instance,
        required,
        receipt,
    }
}

/// The owner's completion is accepted as the operation's.
fn settle(home: &Home, notified: &Notified) {
    let scope = document::operator_identity::request_scope();
    let principal = authenticate(home, &scope);
    let request = home
        .runtime()
        .request(&principal, &scope)
        .on_branch(notified.branch);
    let vocabulary = || home.workflow_vocabulary::<Spec>().unwrap();
    let operation = request
        .mutate(Notice(input()))
        .without_source()
        .idempotency(&505u64)
        .for_workflow_operation_recovery(vocabulary(), &notified.required)
        .unwrap();
    let accepted = request
        .mutate(Advance(input()))
        .without_source()
        .idempotency(&506u64)
        .prepare_workflow_advance(vocabulary(), notified.instance.clone())
        .unwrap()
        .accept_operation_from_owner(&notified.required, &notified.receipt, operation)
        .unwrap();
    assert!(
        matches!(accepted, WorkflowProgressOutcome::Completed(_)),
        "{accepted:?}"
    );
}

fn unsettled(preview: Preview) {
    let Err(BranchDenial::Merge(MergeDenial::WorkflowOperationUnsettled { workflow, subject })) =
        preview
    else {
        panic!("the operation is with its owner: {preview:?}");
    };
    assert_eq!(workflow, "notices");
    assert_eq!(subject.expect("the document").kind(), Some("Document"));
}

#[test]
fn a_workflow_whose_operation_is_with_its_owner_merges_once_it_is_settled() {
    let directory = || Location::Directory(super::super::super::fixture::location());
    for location in [|| Location::MemoryOnly, directory] {
        let home = opened(location());
        let notified = notified(&home);
        let main = home.primary_graph().current_world();
        unsettled(preview(&home, main, notified.branch));
        settle(&home, &notified);
        let Ok(PreviewOutcome::Preview(reviewed)) = preview(&home, main, notified.branch) else {
            panic!("it is settled");
        };
        let scope = document::operator_identity::request_scope();
        let session = home.session(authenticate(&home, &scope));
        let review = reviewed.review().unwrap();
        let merged = session.branches().merge(main, notified.branch, review);
        assert!(
            matches!(merged, Ok(MergeOutcome::Merged { .. })),
            "{merged:?}"
        );
    }
}

#[test]
fn an_operation_is_with_its_owner_after_the_home_is_opened_again() {
    let path = super::super::super::fixture::location();
    let home = opened(Location::Directory(path.clone()));
    drop(notified(&home));
    close(home);
    let home = opened(Location::Directory(path));
    let main = home.primary_graph().current_world();
    let branch = {
        let scope = document::operator_identity::request_scope();
        let session = home.session(authenticate(&home, &scope));
        let name = RefSpec::Branch(BranchName::new("eco").unwrap());
        session.branches().resolve_ref(&name).unwrap().branch()
    };
    unsettled(preview(&home, main, branch));
    close(home);
}
