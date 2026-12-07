use super::*;

#[test]
fn mixed_route_batch_completes_each_settlement_on_its_admitted_route() {
    let root = tempdir().unwrap();
    let (profile, read_request, write_request) = family_locality_fixture();
    let serving = serving_from_initialization_with_work_profile(root.path(), profile);
    let read = admitted_read(&serving, read_request);
    let write = admitted_write(&serving, write_request);
    let identities = [read.intent().identity(), write.intent().identity()];

    let batch = serving.execute_physical_work_batch(
        vec![
            worth_store::physical_runtime::PhysicalExecutorCommand::read(read).unwrap(),
            worth_store::physical_runtime::PhysicalExecutorCommand::exact_write(
                write,
                b"routes!!".as_slice(),
            )
            .unwrap(),
        ]
        .into_boxed_slice(),
    );

    assert!(batch.denied_before_effect().is_empty());
    assert_eq!(batch.executions().len(), 2);
    assert_eq!(
        batch
            .executions()
            .iter()
            .map(|execution| execution.settled().intent().identity())
            .collect::<Vec<_>>(),
        identities
    );
    let closed = serving.close_plan().execute();
    assert!(matches!(
        closed,
        worth_store::physical_runtime::PhysicalStoreCloseOutcome::Closed { .. }
    ));
    assert_eq!(closed.shutdown().work().drain().settled(), identities);
}
