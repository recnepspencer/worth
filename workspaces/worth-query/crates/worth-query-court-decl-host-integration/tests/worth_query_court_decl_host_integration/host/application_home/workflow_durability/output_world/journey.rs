//! A nonempty operation-output record survives real Home close and cold workflow reconstruction.
use super::*;
use worth_query_host::facade::admission::authenticated_principal::*;
use worth_query_host::facade::application_contribution::with_bootstrap_advancement_from_request;
use worth_query_host::facade::application_discovery::{
    WorthQueryWorkflowInstanceRead, WorthQueryWorkflowObservedState,
};
use worth_query_host::facade::application_installation::{
    ApplicationBuildIdentity, WorthQueryApplicationProgramRoster,
};
use worth_query_host::facade::{
    WorthQueryApplicationHome, WorthQueryApplicationHomeLocation, WorthQueryApplicationHomeRequest,
};

worth_query_decl::facade::worth_query_authentication_method!(CertificationMethod);
worth_query_decl::facade::worth_query_authentication_audience!(DocumentRetentionHostAudience);
pub(super) type Home = WorthQueryApplicationHome<Schema, Program>;
pub(super) fn input() -> SetRetentionInput {
    SetRetentionInput {
        identity: document::retention_entry::DOCUMENT_IDENTITY.into(),
        retention_days: 7,
    }
}
pub(super) fn open(path: &std::path::Path) -> Home {
    open_at(WorthQueryApplicationHomeLocation::Directory(
        path.to_owned(),
    ))
}
pub(super) fn open_at(location: WorthQueryApplicationHomeLocation) -> Home {
    let request = WorthQueryApplicationHomeRequest::new(
        location,
        ApplicationProgramAuthoring::<Schema, Program>::begin()
            .with_schema(&Schema::declaration().unwrap())
            .validated_program()
            .unwrap(),
        WorthQueryApplicationProgramRoster::new(),
        Schema::declaration().unwrap(),
        ((),),
        ApplicationBuildIdentity::parse(env!("WORTH_IMPLEMENTATION_BUILD_ID")).unwrap(),
        document::host::host_limits(WorthQueryAdmissionClock::system()),
        seed::seed,
    );
    let lease = super::super::super::checkpoint_capture::lease(256 << 20);
    let home = with_bootstrap_advancement_from_request(
        worth_execution::ExecutionRequest::leased(&lease),
        |phase| request.open_in_advancement(&phase).unwrap(),
    )
    .unwrap();
    let spec = worth_query_host::facade::domain::WorthQueryApplicationWorkflowSpecInstallation::<
        Schema,
        Spec,
        Program,
    >::begin(
        home.runtime().installed_schema(),
        home.runtime().installed_program(),
        document::workflow::workflow_resources(),
    )
    .operation::<ControlBinding>()
    .unwrap()
    .operation::<Binding>()
    .unwrap()
    .operation::<NoticeBinding>()
    .unwrap()
    .authoring_capability::<ControlCapability, ControlOperation, SetRetentionInput>()
    .unwrap()
    .instance_start_capability::<StartCapability, ControlOperation, SetRetentionInput>()
    .unwrap()
    .advance_capability::<AdvanceCapability, ControlOperation, SetRetentionInput>()
    .unwrap()
    .finish()
    .unwrap();
    let authentication = document::workflow::install_certification_authentication_with_clock(
        home.runtime().installed_schema(),
    )
    .0;
    home.retain_workflow_spec(spec, authentication.signing_owner())
        .unwrap()
}
pub(super) fn authenticate(
    home: &Home,
    scope: &WorthQueryRequestScope,
) -> WorthQueryAuthenticatedExternalPrincipal<Schema> {
    let adapter = admit_authentication_adapter(
        home.runtime().installed_schema(),
        WorthQueryAuthenticationAdapterAdmission::new(
            WorthQueryAuthenticationAudience::of(DocumentRetentionHostAudience),
            WorthQueryAuthenticationMethod::of(CertificationMethod),
            scope.clock().clone(),
        ),
        document::operator_identity::OperatorAdapter,
    )
    .unwrap();
    document::operator_identity::block_on(adapter.authenticate((), scope)).unwrap()
}
pub(super) fn close(home: Home) {
    let lease = super::super::super::checkpoint_capture::lease(256 << 20);
    home.close(&worth_execution::ExecutionRequest::leased(&lease))
        .unwrap()
        .reclaim();
}
pub(super) fn advance(
    home: &Home,
    instance: PublishedWorkflowInstanceRef,
    key: u64,
) -> WorkflowProgressOutcome {
    let scope = document::operator_identity::request_scope();
    let principal = authenticate(home, &scope);
    home.runtime()
        .request(&principal, &scope)
        .on_branch(instance.branch())
        .mutate(Advance(input()))
        .without_source()
        .idempotency(&key)
        .prepare_workflow_advance(home.workflow_vocabulary::<Spec>().unwrap(), instance)
        .unwrap()
        .execute()
}
pub(super) fn read(
    home: &Home,
    original: &WorthQueryWorkflowInstanceDiscoveryIntent<Schema>,
) -> WorthQueryWorkflowInstanceRead {
    let scope = document::operator_identity::request_scope();
    let principal = authenticate(home, &scope);
    let request = home.runtime().request(&principal, &scope);
    let basis = request.retain_current_read().unwrap();
    request
        .at(&basis)
        .read_original_workflow::<Spec, Read, Read>(
            home.workflow_vocabulary::<Spec>().unwrap(),
            original,
            input(),
            input(),
        )
        .unwrap()
}
#[test]
fn directory_workflow_retains_a_nonempty_operation_output_inventory_across_close() {
    let path = super::super::super::fixture::location();
    let home = open(&path);
    let (identity, original) = perform_workflow_operation(&home, true);
    close(home);
    let home = open(&path);
    let instance = match read(&home, &original) {
        WorthQueryWorkflowInstanceRead::Live { instance, .. } => instance,
        _ => panic!("original workflow remains live"),
    };
    assert_eq!(instance.entity_id(), identity);
    assert!(
        matches!(advance(&home, instance, 406), WorkflowProgressOutcome::Completed(done) if done.node_path() == "done")
    );
    close(home);
    let home = open(&path);
    match read(&home, &original) {
        WorthQueryWorkflowInstanceRead::Historical { observation, .. } => {
            assert_eq!(
                observation.state(),
                WorthQueryWorkflowObservedState::Completed
            );
            assert_eq!(
                observation.recorded_paths(),
                &["propose", "preserve", "done"]
            );
        }
        _ => panic!("nonempty output survived final reopen"),
    }
    close(home);
}

#[test]
fn memory_replays_a_recorded_workflow_operation_with_zero_caller_work() {
    let home = open_at(WorthQueryApplicationHomeLocation::MemoryOnly);
    perform_workflow_operation(&home, false);
    close(home);
}

fn perform_workflow_operation(
    home: &Home,
    verify_undo_labels: bool,
) -> (
    worth_relational::facade::identity::EntityId,
    WorthQueryWorkflowInstanceDiscoveryIntent<Schema>,
) {
    let mut graph = ApplicationWorkflowDefinitionBuilder::<Spec>::new(
        "output-records",
        document::workflow::definition_limits(),
    )
    .unwrap();
    let propose = graph
        .operation_binding::<ControlBinding>("propose")
        .unwrap();
    let effect = graph.operation_binding::<Binding>("preserve").unwrap();
    let done = graph.terminal("done").unwrap();
    graph
        .start(&propose)
        .control(
            &propose,
            ApplicationWorkflowControlOutcome::Completed,
            &effect,
        )
        .control(&effect, ApplicationWorkflowControlOutcome::Completed, &done)
        .operation_input(&propose, &effect);
    let (instance, original) = {
        let scope = document::operator_identity::request_scope();
        let principal = authenticate(home, &scope);
        let request = home.runtime().request(&principal, &scope);
        let contract = home
            .retained_workflow_spec::<Spec>()
            .expect("workflow registered")
            .bind_definition(graph.finish().unwrap().validate().unwrap())
            .unwrap();
        let definition = match request
            .mutate(Control(input()))
            .without_source()
            .idempotency(&401u64)
            .prepare_workflow_publication(contract, WorkflowDefinitionExpectedPredecessor::Absent)
            .unwrap()
            .execute()
        {
            WorkflowDefinitionPublicationOutcome::Published(done) => done.definition().clone(),
            other => panic!("definition: {other:?}"),
        };
        let start = request
            .mutate(Start(input()))
            .without_source()
            .idempotency(&402u64)
            .prepare_workflow_instance_start(
                home.workflow_vocabulary::<Spec>().unwrap(),
                definition,
            )
            .unwrap();
        let original = start.discovery_intent();
        let instance = match start.execute() {
            WorkflowInstanceStartOutcome::Started(done) => done.instance().clone(),
            other => panic!("start: {other:?}"),
        };
        assert!(matches!(
            request
                .mutate(Control(input()))
                .without_source()
                .idempotency(&403u64)
                .prepare_workflow_proposal(
                    home.workflow_vocabulary::<Spec>().unwrap(),
                    instance.clone()
                )
                .unwrap()
                .execute(),
            WorkflowProposalOutcome::Published(_)
        ));
        (instance, original)
    };
    let identity = instance.entity_id();
    let required = match advance(home, instance.clone(), 404) {
        WorkflowProgressOutcome::AwaitingOperation(required) => required,
        other => panic!("output need: {other:?}"),
    };
    {
        let scope = document::operator_identity::request_scope();
        let principal = authenticate(home, &scope);
        let session = home.session(&principal).on_branch(required.branch());
        let before = verify_undo_labels.then(|| session.undo().cursor().unwrap());
        use worth_query_host::facade::diagnostics::{TransactionKind, TransactionTapConfig};
        let tap = home
            .diagnostics()
            .subscribe_transactions(TransactionTapConfig::bounded(4).unwrap(), || {})
            .unwrap();
        let commit = session
            .with_step_label("Advance Stage")
            .unwrap()
            .workflows()
            .execute_operation::<Spec, _>(&required, Intent(input()), &405)
            .unwrap();
        let retry = session
            .clone()
            .with_budget(worth_foundational::facade::ExecutionBudget::new(
                std::num::NonZeroUsize::MIN,
                None,
                Some(0),
            ))
            .workflows()
            .execute_operation::<Spec, _>(&required, Intent(input()), &405);
        use worth_query_host::facade::{
            WorthQuerySessionRunDenial, WorthQuerySessionWorkflowOperationDenial,
        };
        match retry {
            Err(WorthQuerySessionWorkflowOperationDenial::Run(
                WorthQuerySessionRunDenial::AlreadyCommitted(receipt),
            )) => assert_eq!(
                receipt.commit_reference(),
                commit.receipt().commit_reference()
            ),
            Err(WorthQuerySessionWorkflowOperationDenial::Run(
                WorthQuerySessionRunDenial::RecoveredCommitted(receipt),
            )) => assert_eq!(
                receipt.commit_reference(),
                commit.receipt().commit_reference()
            ),
            other => panic!("the zero-work retry must resolve the recorded operation: {other:?}"),
        }
        assert!(commit
            .receipt()
            .outputs_of::<Outputs>()
            .unwrap()
            .entity::<DocumentOutput>()
            .is_ok());
        let events = tap.drain_since(0).events;
        assert_eq!(events.len(), 1, "{events:#?}");
        assert_eq!(events[0].kind, TransactionKind::Workflow);
        assert_eq!(
            events[0].resulting_head.unwrap().selected_commit(),
            commit
                .receipt()
                .committed_product_publication()
                .composite_commit()
        );
        if let Some(before) = before {
            let cursor = session.undo().cursor().unwrap();
            assert_eq!(events[0].resulting_head, Some(cursor.head));
            assert_eq!(cursor.current_label.as_deref(), Some("Advance Stage"));
            assert_eq!(cursor.next_undo_label.as_deref(), Some("Advance Stage"));
            let undone = session.undo().undo(cursor.head).unwrap();
            assert_eq!(undone.cursor.current_label, before.current_label);
            assert_eq!(
                undone.cursor.next_redo_label.as_deref(),
                Some("Advance Stage")
            );
            let redone = session.undo().redo(undone.current_head).unwrap();
            assert_eq!(
                redone.cursor.current_label.as_deref(),
                Some("Advance Stage")
            );
        }
    }
    (identity, original)
}
