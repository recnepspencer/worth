use super::*;
use std::num::NonZeroUsize;
use worth_execution::ExecutionRequest;

#[test]
fn management_ports_expose_committed_history_and_close_custody() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let court = crate::court::ordinary_context::CompositeSupplyChainCourt::compile();
    let root = court.bootstrap();
    let prepared = court.prepare_cargo(&request, &root, "5");
    let RuntimeWorldPublicationOutcome::Performed(delivery) =
        court.world.publication_port().execute_without_signal(
            request,
            prepared,
            &RuntimeWorldCancellationSource::new().token(),
        )
    else {
        panic!("cargo publication must perform");
    };
    assert!(matches!(
        court.world.close_blockers(&request),
        Err(RuntimeWorldCloseDenial::UndeliveredPublication)
    ));
    let delivery = delivery.consume();
    let head = court.observe(&root);

    let observation = court.world.observation_port();
    let inventory: InstalledProductBranches =
        observation.installed_product_branches(&request).unwrap();
    assert_eq!(inventory.branches().len(), 1);
    assert_eq!(
        inventory.branches()[0].selected_commit(),
        head.selected_commit()
    );

    let ancestry = observation
        .trace_product_branch_ancestry(&request, head.lifecycle_incarnation(), NonZeroUsize::new(1))
        .unwrap();
    assert_eq!(
        ancestry.commits().next().unwrap().identity(),
        head.selected_commit()
    );
    assert_eq!(ancestry.next_parent(), Some(root.selected_commit()));

    let port = court.world.inspection_port();
    let publications = port
        .performed_publication_page_with_request(&request, None, NonZeroUsize::new(8).unwrap())
        .unwrap();
    assert_eq!(publications.rows().len(), 1);
    assert_eq!(
        publications.rows()[0].commit().identity(),
        head.selected_commit()
    );
    let key = RuntimeWorldRetentionKey::relational(head.basis());
    assert!(port
        .inspect_retention_with_request(&request, &key)
        .unwrap()
        .is_some());

    court.world.close_blockers(&request).unwrap();
    assert!(matches!(
        court.world.result_snapshot_cleanup_after_close(&request),
        Err(RuntimeWorldResultSnapshotCleanupDenial::CloseNotCompleted)
    ));
    drop((ancestry, publications, delivery, root, head));
    court.finish();
}
