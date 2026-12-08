use super::*;

pub(in super::super) fn seed_approved_workflow(
    home: &WorkflowHome,
    auth: &CertificationAuthenticationOwner,
) -> WorthQueryWorkflowInstanceDiscoveryIntent<Schema> {
    let (instance, original) = publish_and_start_workflow(home);
    approve_workflow(home, auth, instance);
    original
}

fn publish_and_start_workflow(
    home: &WorkflowHome,
) -> (
    PublishedWorkflowInstanceRef,
    WorthQueryWorkflowInstanceDiscoveryIntent<Schema>,
) {
    let runtime = home.runtime().runtime();
    let scope = request_scope();
    let operator = authenticate_operator(runtime.installed_schema(), &scope);
    let installed = home
        .runtime()
        .with_host_advancement(|phase| {
            home.workflow_vocabulary::<GovernedDocumentWorkflow>()
                .unwrap()
                .workflow_spec_on(&phase, runtime.current_world())
                .unwrap()
        })
        .unwrap();
    let contract = installed
        .bind_definition(correctable_workflow_def())
        .unwrap();
    let WorkflowDefinitionPublicationOutcome::Published(published) = runtime
        .request(&operator, &scope)
        .mutate(authoring_intent())
        .without_source()
        .idempotency(&KEY_PUB)
        .prepare_workflow_publication(contract, WorkflowDefinitionExpectedPredecessor::Absent)
        .unwrap()
        .execute()
    else {
        panic!("correctable workflow definition must publish");
    };
    let prepared_start = runtime
        .request(&operator, &scope)
        .mutate(WorkflowInstanceStartIntent {
            input: WorkflowInstanceStartInput {
                document_identity: DOCUMENT_IDENTITY.to_owned(),
            },
        })
        .without_source()
        .idempotency(&KEY_START)
        .prepare_workflow_instance_start(
            home.workflow_vocabulary::<GovernedDocumentWorkflow>()
                .unwrap(),
            published.definition().clone(),
        )
        .unwrap();
    let original = prepared_start.discovery_intent();
    let WorkflowInstanceStartOutcome::Started(started) = prepared_start.execute() else {
        panic!("workflow instance must start");
    };
    (started.instance().clone(), original)
}

fn approve_workflow(
    home: &WorkflowHome,
    auth: &CertificationAuthenticationOwner,
    instance: PublishedWorkflowInstanceRef,
) {
    let runtime = home.runtime().runtime();
    let scope = request_scope();
    let operator = authenticate_operator(runtime.installed_schema(), &scope);
    let WorkflowProposalOutcome::Published(proposed) = runtime
        .request(&operator, &scope)
        .on_branch(instance.branch())
        .mutate(authoring_intent())
        .without_source()
        .idempotency(&KEY_PROPOSE)
        .prepare_workflow_proposal(
            home.workflow_vocabulary::<GovernedDocumentWorkflow>()
                .unwrap(),
            instance.clone(),
        )
        .unwrap()
        .execute()
    else {
        panic!("proposal must publish");
    };
    run_assessment(home, instance.clone(), 5004, 5005);
    run_assessment(home, instance.clone(), 5006, 5007);
    assert!(matches!(
        advance(home, instance.clone(), KEY_JOIN),
        WorkflowProgressOutcome::Completed(_)
    ));
    let WorkflowProgressOutcome::AwaitingApproval(required) =
        advance(home, instance.clone(), KEY_ADV_APPROVAL)
    else {
        panic!("workflow must await approval");
    };
    let reviewer = authenticate_reviewer(runtime.installed_schema(), &scope);
    let signing = runtime
        .request(&reviewer, &scope)
        .on_branch(instance.branch())
        .mutate(WorkflowApprovalIntent {
            input: WorkflowAdvanceInput {
                document_identity: DOCUMENT_IDENTITY.to_owned(),
            },
        })
        .without_source()
        .idempotency(&KEY_APPROVE)
        .prepare_workflow_approval(
            home.workflow_vocabulary::<GovernedDocumentWorkflow>()
                .unwrap(),
            instance,
            &required,
            proposed.proposal(),
            WorkflowApprovalDecision::Approve,
        )
        .unwrap();
    let intent = signing.authentication_intent().cloned().unwrap();
    let event = poll_ready(auth.authenticate((), &reviewer, intent, &scope)).unwrap();
    assert!(matches!(
        signing.sign(&event).unwrap().execute(),
        WorkflowProgressOutcome::Completed(_)
    ));
}

fn poll_ready<F: std::future::Future>(future: F) -> F::Output {
    struct NoopWake;
    impl std::task::Wake for NoopWake {
        fn wake(self: Arc<Self>) {}
    }
    let waker = std::task::Waker::from(Arc::new(NoopWake));
    let mut cx = std::task::Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        if let std::task::Poll::Ready(out) = future.as_mut().poll(&mut cx) {
            return out;
        }
        std::thread::yield_now();
    }
}
