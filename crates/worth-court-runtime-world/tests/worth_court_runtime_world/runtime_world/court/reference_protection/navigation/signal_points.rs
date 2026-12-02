//! Signal-only and mixed moves on a Memory owner.
use super::*;
use crate::court::ordinary_context::CompositeSupplyChainCourt;

#[test]
fn signal_only_and_mixed_steps_reselect_the_retained_memory_points() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    for mixed in [false, true] {
        let court = CompositeSupplyChainCourt::compile();
        let base = court.bootstrap();
        let token = RuntimeWorldCancellationSource::new().token();
        let intent = CompositePublicationIntent::with_signal(
            mixed.then(worth_relational::facade::mvcc::RelationalTransactionIntent::ordinary),
        );
        let intent = if mixed {
            intent.with_prepared_relational_candidate(court.records.candidate(
                &request,
                base.basis().relational_basis(),
                "grain",
                "9",
            ))
        } else {
            intent
        };
        let port = court.world.publication_port();
        let prepared = port
            .prepare_with_signal(base.clone(), intent, &token, None)
            .unwrap();
        let RuntimeWorldPublicationOutcome::Performed(done) = port.execute_with_signal(
            request,
            prepared,
            &mut court.context(&request, &base),
            &token,
            |_| Ok(()),
        ) else {
            panic!("Signal-changing publication")
        };
        drop(done.consume());
        let tip = court.observe(&base);
        let ports = court.world.branch_port();
        let target = |from: &ProductBranchObservation, to: &ProductBranchObservation| {
            ports
                .observe_recorded_step(&request, from, to.selected_commit().ordinal(), BUDGET)
                .unwrap()
        };
        assert_ne!(
            base.basis().signal_basis().observation(),
            tip.basis().signal_basis().observation()
        );
        let undone = ports
            .navigate_product_branch(&request, &tip, &target(&tip, &base))
            .unwrap();
        assert_eq!(
            undone.basis().signal_basis().observation(),
            base.basis().signal_basis().observation()
        );
        assert_eq!(court.observe(&base), undone);
        let redone = ports
            .navigate_product_branch(&request, &undone, &target(&undone, &tip))
            .unwrap();
        assert_eq!(
            redone.basis().signal_basis().observation(),
            tip.basis().signal_basis().observation()
        );
        assert_eq!(court.observe(&base), redone);
        let grain = |head: &ProductBranchObservation| {
            court
                .records
                .read(&request, head.basis().relational_basis())
                .records["grain"]
                .clone()
        };
        assert_eq!(grain(&undone), grain(&base));
        assert_eq!(
            grain(&redone),
            if mixed { "9".to_owned() } else { grain(&base) }
        );
        drop((base, tip, undone, redone));
        court.finish();
    }
}

#[test]
fn a_fresh_signal_edit_can_commit_from_the_undone_memory_head() {
    use crate::court::ordinary_context::routing::INPUT;
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let court = CompositeSupplyChainCourt::compile();
    let base = court.bootstrap();
    let token = RuntimeWorldCancellationSource::new().token();
    let port = court.world.publication_port();
    let edit = |head: &ProductBranchObservation| {
        let prepared = port
            .prepare_with_signal(
                head.clone(),
                CompositePublicationIntent::with_signal(None),
                &token,
                None,
            )
            .unwrap();
        let outcome = port.execute_with_signal(
            request,
            prepared,
            &mut court.context(&request, head),
            &token,
            |tx| tx.mark_changed(court.nodes.source, INPUT),
        );
        let RuntimeWorldPublicationOutcome::Performed(done) = outcome else {
            panic!("Signal edit: {outcome:?}");
        };
        drop(done.consume());
        court.observe(head)
    };
    let tip = edit(&base);
    let branches = court.world.branch_port();
    let target = branches
        .observe_recorded_step(&request, &tip, base.selected_commit().ordinal(), BUDGET)
        .unwrap();
    let undone = branches
        .navigate_product_branch(&request, &tip, &target)
        .unwrap();
    let edited = edit(&undone);
    assert_eq!(edited.parent_commit(), Some(base.selected_commit()));
    assert!(
        edited.basis().signal_basis().observation().generation()
            > tip.basis().signal_basis().observation().generation()
    );
    drop((base, tip, target, undone, edited));
    court.finish();
}
