pub(crate) use worth_query_bank_testkit_server::facade::estate_operations::phase8_safe_retry_pending::*;

#[test]
fn safe_retry_names_a_pending_completion_publication_then_the_completion() {
    let (world, handle, token, original) =
        completed_before_the_source_installs("safe-retry-publication-pending", 83);
    let handle = refused_retry(
        &world,
        handle,
        WorthQueryRecoveryHandleDenialKind::CompletionPublicationPending,
    );
    let bank = &world.fixture.world.runtime;
    let route = install_completion_source(bank, original.live_receipt().unwrap());
    assert_eq!(
        deliver_completion(bank, &route),
        worth_query_host::facade::primary_graph::WorthQueryInboundReceiptPosture::Performed
    );
    refused_retry(
        &world,
        handle,
        WorthQueryRecoveryHandleDenialKind::AlreadyCompleted,
    );
    assert!(
        world
            .fixture
            .world
            .runtime
            .observe_estate_rail_completion(&route, token)
            .is_some(),
        "the authenticated callback published the retained completion into the terminal owner"
    );
}
