use {
    crate::owned_async::ordinary_context::fixture::completion,
    crate::owned_async::ordinary_context::fixture::source_commit,
};

#[test]
fn populated_zero_version_fork_keeps_native_commit_through_completion_and_revalidation() {
    let host = crate::test_execution_policy::serial_request();
    let execution = worth_execution::ExecutionRequest::serial(&host);
    let court = crate::owned_async::ordinary_context::fixture::AsyncSourceCourt::new();
    let committed = court.publish(execution, &court.empty);
    let fork = court.fork(&committed, "async-fork");
    let native = fork.basis().relational_basis().observation();
    assert_eq!(
        native.truth_version().as_u64(),
        0,
        "fork resets the branch counter"
    );
    let selected = native
        .commit_id()
        .expect("fork retains a committed native target");
    assert_ne!(selected.0, native.truth_version().as_u64());

    // Sibling publication and abandoned preparation move global issuance without
    // moving the selected fork. Neither is authority for its source commit.
    drop(court.prepare(&execution, &committed));
    let sibling = court.publish(execution, &committed);
    let sibling_commit = sibling
        .basis()
        .relational_basis()
        .observation()
        .commit_id()
        .unwrap();
    assert!(
        sibling_commit.0 > selected.0 + 1,
        "abandoned preparation burns an occurrence"
    );
    let lease = court.lease(&fork);
    let owner = court
        .world
        .publication_port()
        .admit_unqueued_owned_async_request(
            &court.bridge.conditional_execution_view(),
            &court.declaration,
            &fork,
            &lease,
        )
        .expect("populated fork reaches the real Signal admission");
    let request = owner.retained_request().unwrap();
    let expected =
        worth_runtime_bridge::facade::TruthCommitIdentity::from_relational_commit_id(selected.0);
    assert_eq!(
        source_commit(&request),
        &expected,
        "admitted source equals native reference target"
    );
    assert_eq!(
        court
            .bridge
            .owned_async_active_request_count(&request)
            .unwrap(),
        1
    );
    let validated = court
        .bridge
        .validate_owned_async_completion_envelope(&request, completion(&request))
        .unwrap();
    let completed = court
        .bridge
        .admit_owned_async_completion(&request, &validated)
        .unwrap();
    assert!(completed.report().admitted_completion().is_some());
    assert_eq!(source_commit(&request), &expected);
    court.bridge.retire_owned_async_request(&request).unwrap();
    assert_eq!(
        court
            .bridge
            .owned_async_active_request_count(&request)
            .unwrap(),
        0
    );

    let mut owner = court
        .world
        .publication_port()
        .admit_unqueued_owned_async_request(
            &court.bridge.conditional_execution_view(),
            &court.declaration,
            &fork,
            &lease,
        )
        .unwrap();
    let request = owner.retained_request().unwrap();
    let sibling_lease = court.lease(&sibling);
    court
        .world
        .publication_port()
        .revalidate_managed_owned_async_request(
            &court.bridge.conditional_execution_view(),
            &mut owner,
            &sibling,
            &sibling_lease,
        )
        .unwrap();
    let replacement = owner.request().unwrap();
    assert_eq!(
        source_commit(replacement),
        &worth_runtime_bridge::facade::TruthCommitIdentity::from_relational_commit_id(
            sibling_commit.0
        )
    );
    assert_eq!(
        source_commit(&request),
        &expected,
        "original binding remains immutable"
    );
    let obsolete = court
        .bridge
        .validate_owned_async_completion_envelope(&request, completion(&request))
        .unwrap();
    let obsolete = court
        .bridge
        .admit_owned_async_completion(&request, &obsolete)
        .unwrap();
    assert!(obsolete.report().admitted_completion().is_none());
    assert!(
        obsolete.report().denied_completion().is_some(),
        "superseded request cannot complete its replacement"
    );
    court
        .bridge
        .retire_owned_async_request(replacement)
        .unwrap();
    assert_eq!(
        court
            .bridge
            .owned_async_active_request_count(replacement)
            .unwrap(),
        0
    );
}

#[test]
fn empty_source_refuses_before_signal_and_preserves_original_request_custody() {
    let host = crate::test_execution_policy::serial_request();
    let execution = worth_execution::ExecutionRequest::serial(&host);
    let court = crate::owned_async::ordinary_context::fixture::AsyncSourceCourt::new();
    let empty_lease = court.lease(&court.empty);
    let denial = court
        .world
        .publication_port()
        .admit_unqueued_owned_async_request(
            &court.bridge.conditional_execution_view(),
            &court.declaration,
            &court.empty,
            &empty_lease,
        );
    assert!(matches!(
        denial,
        Err(worth_runtime_world::facade::RuntimeWorldOwnedAsyncRequestAdmissionDenial::NoCommittedSource)
    ));

    let committed = court.publish(execution, &court.empty);
    let committed_lease = court.lease(&committed);
    let mut owner = court
        .world
        .publication_port()
        .admit_unqueued_owned_async_request(
            &court.bridge.conditional_execution_view(),
            &court.declaration,
            &committed,
            &committed_lease,
        )
        .expect("committed twin admits with unchanged installed declaration");
    let request = owner.retained_request().unwrap();
    assert_eq!(
        court
            .bridge
            .owned_async_active_request_count(&request)
            .unwrap(),
        1,
        "empty refusal created no hidden request"
    );
    let denied = court
        .world
        .publication_port()
        .revalidate_managed_owned_async_request(
            &court.bridge.conditional_execution_view(),
            &mut owner,
            &court.empty,
            &empty_lease,
        );
    assert!(matches!(
        denied,
        Err(worth_runtime_world::facade::RuntimeWorldOwnedAsyncManagedRevalidationDenial::NoCommittedSource)
    ));
    assert_eq!(
        court
            .bridge
            .owned_async_active_request_count(&request)
            .unwrap(),
        1,
        "refused revalidation preserves original custody"
    );

    let mismatch = court
        .world
        .publication_port()
        .admit_unqueued_owned_async_request(
            &court.bridge.conditional_execution_view(),
            &court.declaration,
            &committed,
            &empty_lease,
        );
    assert!(matches!(
        mismatch,
        Err(worth_runtime_world::facade::RuntimeWorldOwnedAsyncRequestAdmissionDenial::RelationalSourceMismatch)
    ));
    let foreign = crate::owned_async::ordinary_context::fixture::AsyncSourceCourt::new();
    let foreign_denial = foreign
        .world
        .publication_port()
        .admit_unqueued_owned_async_request(
            &court.bridge.conditional_execution_view(),
            &court.declaration,
            &committed,
            &committed_lease,
        );
    assert!(matches!(
        foreign_denial,
        Err(
            worth_runtime_world::facade::RuntimeWorldOwnedAsyncRequestAdmissionDenial::ForeignOwner
        )
    ));
    court.bridge.retire_owned_async_request(&request).unwrap();
    assert_eq!(
        court
            .bridge
            .owned_async_active_request_count(&request)
            .unwrap(),
        0
    );
}
#[path = "branch_head/mod.rs"]
pub(crate) mod branch_head;
#[path = "initial_custody/mod.rs"]
pub(crate) mod initial_custody;
#[path = "managed/mod.rs"]
pub(crate) mod managed;
#[path = "managed_replacement/mod.rs"]
pub(crate) mod managed_replacement;
#[path = "native_replacement/mod.rs"]
pub(crate) mod native_replacement;
#[path = "process_local_retention/mod.rs"]
pub(crate) mod process_local_retention;
#[path = "service_affinity/mod.rs"]
pub(crate) mod service_affinity;
#[path = "source_clock/mod.rs"]
pub(crate) mod source_clock;

mod retained_definition;
