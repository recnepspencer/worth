//! Genuine scalar directory construction across page growth and AVL rotations.
use super::*;
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};

#[test]
fn dense_lookup_follows_the_map_when_an_overlay_row_is_withdrawn_and_reinserted() {
    let mut directory = RecordSlotDirectory::default();
    directory.insert(0).unwrap();
    let host = SerialRequest::from_memory(
        SerialMemoryBudget::new(None),
        CancellationSource::new().token(),
        None,
    );
    let request = ExecutionRequest::serial(&host);
    directory.insert_for_request(1, &request).unwrap();
    assert_eq!(directory.dense_prefix, 2);
    assert_eq!(directory.physical_index(1), Some(1));

    let predecessor = directory.clone();
    assert_eq!(directory.remove(0), Some(0));
    assert_eq!(directory.physical_index(0), None);
    assert_eq!(predecessor.physical_index(0), Some(0));
    directory.insert_for_request(0, &request).unwrap();
    assert_eq!(directory.physical_index(0), Some(2));
    assert_eq!(directory.physical_index(1), Some(1));

    let mut sparse = RecordSlotDirectory::default();
    sparse.insert(40).unwrap();
    assert_eq!(sparse.physical_index(0), None);
    assert_eq!(sparse.physical_index(40), Some(0));
}

#[test]
fn controlled_scalar_directory_preserves_bijection_and_final_owner_refund() {
    let budget = SerialMemoryBudget::new(Some(2 * 1024 * 1024));
    let host = SerialRequest::from_memory(budget.clone(), CancellationSource::new().token(), None);
    let request = ExecutionRequest::serial(&host);
    let mut directory = RecordSlotDirectory::default();
    for index in 0..129 {
        directory
            .insert_for_request(1000 + index * 17, &request)
            .unwrap();
    }
    let old = directory.clone();
    directory.insert_for_request(9, &request).unwrap();
    for physical in 0..129 {
        let logical = 1000 + physical * 17;
        assert_eq!(directory.physical_index(logical), Some(physical));
        assert_eq!(directory.logical_slot(physical), Some(logical));
        assert_eq!(old.physical_index(logical), Some(physical));
    }
    assert_eq!(directory.physical_index(9), Some(129));
    assert_eq!(old.physical_index(9), None);
    assert!(budget.charged_memory_bytes() > 0);
    drop(directory);
    assert!(budget.charged_memory_bytes() > 0);
    drop(old);
    assert_eq!(budget.charged_memory_bytes(), 0);
}

#[test]
fn dense_append_uses_the_exact_complete_directory() {
    let mut prior = RecordSlotDirectory::default();
    for slot in 0..33 {
        prior.insert(slot).unwrap();
    }
    let mut source = prior.clone();
    source.insert(33).unwrap();
    let mut published = prior.clone();
    assert!(published.adopt_dense_append(&source, 33));
    assert_eq!(published.occupied_slots(), source.occupied_slots());
    assert_eq!(published.physical_index(33), Some(33));
    assert_eq!(prior.physical_index(33), None);

    source.remove(0).unwrap();
    assert!(!prior.adopt_dense_append(&source, 33));
    assert_eq!(prior.physical_index(0), Some(0));
}
