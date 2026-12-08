use std::collections::BTreeSet;

use super::{close, open, ExecutionRequest, HomeQueryJournalOwners};
use worth_query_host::facade::storage::PhysicalReclaimBudget;

#[test]
fn reconciled_query_output_chunks_enter_ordinary_home_reclamation() {
    let directory = tempfile::tempdir().unwrap();
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let fixture = open(directory.path(), &execution);
    drop(fixture.bootstrap_root(&execution));
    let medium = HomeQueryJournalOwners::attach(&fixture.home)
        .unwrap()
        .query_obligations_medium();
    let retired = vec![0x7b; 128 * 1024];
    let retained = b"still selected".to_vec();
    let blobs = medium
        .retain_output_blobs(&execution, vec![retired, retained.clone()])
        .unwrap();
    medium
        .reconcile_output_blobs(&execution, &BTreeSet::from([blobs[1]]))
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
