use super::{close, drive, obligations, open, ExecutionRequest, Outcome};
use worth_foundational::facade::DurableCompositeCommitIdentity;
use worth_query_execution::facade::query_obligations::{
    QueryAcceptedOutputReference, QueryObligationLedger, QueryObligationPublicationGenerations,
    QueryObligationRecord,
};
use worth_query_host::facade::storage::PhysicalReclaimBudget;
use worth_runtime_world::facade::RuntimeWorldCancellationSource;

#[test]
fn reconciled_query_output_chunks_enter_ordinary_home_reclamation() {
    let directory = tempfile::tempdir().unwrap();
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let fixture = open(directory.path(), &execution);
    let root = fixture.bootstrap_root(&execution);
    let mut expected = root.product_branch().clone();
    drop(root);
    let medium = obligations(&fixture);
    let retired = vec![0x7b; 128 * 1024];
    let retained = b"still selected".to_vec();
    let blobs = medium
        .retain_output_blobs(&execution, vec![retired, retained.clone()])
        .unwrap();
    let mut ledger = QueryObligationLedger::empty(fixture.home.home_identity());
    let mut generations = QueryObligationPublicationGenerations::from_journal(&ledger);
    let cancellation = RuntimeWorldCancellationSource::new();
    let token = cancellation.token();
    for (index, payload) in blobs.iter().copied().enumerate() {
        let prepared = fixture.prepare_publication(
            &execution,
            expected,
            crate::batches::create(index),
            &token,
        );
        let mut performed = fixture.publish(&execution, prepared, &token).consume();
        let commit = performed.commit().identity();
        let commit = DurableCompositeCommitIdentity::from_recorded(
            commit.owner_identity().durable().unwrap(),
            commit.ordinal(),
        );
        expected = performed.take_successor_observation().unwrap();
        let record =
            QueryObligationRecord::AcceptedOutputGroup(vec![QueryAcceptedOutputReference {
                commit,
                branch: "primary".to_owned(),
                producer: "producer.reclaimed".to_owned(),
                scope: (1, 2, 3),
                partition: [7; 32],
                source_scope_owned: false,
                payload,
            }]);
        let frame = ledger.prepare(record, &mut generations).unwrap();
        let Outcome::Committed(_) = drive(medium.as_ref(), &frame, &execution) else {
            panic!("the output must enter the durable obligation journal");
        };
        ledger.readmit(frame).unwrap();
    }
    drop(expected);
    let references = ledger.output_blob_references();
    assert!(references.retained().iter().copied().eq([blobs[1]]));
    medium
        .reconcile_output_blobs(&execution, &references)
        .unwrap();
    assert!(medium.read_output_blob(&execution, blobs[0]).is_err());

    fixture
        .home
        .storage()
        .reclaim_within_budget(&execution, PhysicalReclaimBudget::new(64, 64 << 20))
        .unwrap();
    // The catalog no longer holds the displaced payload at zero references.
    let blobs_still_unreferenced = fixture
        .home
        .blobs()
        .unwrap()
        .reclaim_unreferenced(64)
        .unwrap();
    assert_eq!(blobs_still_unreferenced.reclaimed_chunks, 0);
    assert_eq!(
        medium.read_output_blob(&execution, blobs[1]).unwrap(),
        retained
    );
    drop(medium);
    close(fixture.home, &execution);
}
