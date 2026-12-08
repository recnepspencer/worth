//! Checkpoint liveness against foreign pool holds. An admitted drop's
//! checkpoint uses its standing capture reservation even when a foreign
//! scope leaves one ordinary byte. Retirement also needs a write allocation
//! and resumes once enough ordinary bytes are available. Ordinary reopen
//! never holds released-drop custody (it requires C.8), so the entry
//! reservation is proven on the C.8 rejoin in production_entry.

#[allow(unused_imports)]
use crate::physical_blob_journeys::checkpoint_liveness::*;

use worth_store_testkit_store::fixture::serving_from_initialization;
use worth_store_testkit_store::physical_blob_journeys::checkpoint_capture_envelope::release_one_batch;

#[test]
fn admitted_drop_checkpoints_and_retires_under_a_foreign_hold() {
    let directory = tempfile::tempdir().unwrap();
    let serving = serving_from_initialization(directory.path());
    let mut receipt = release_one_batch(&serving, 0x31, true);
    assert_eq!(
        receipt.retirement(),
        worth_store::physical_runtime::BlobReclaimRetirement::Pending(
            worth_store::physical_runtime::PhysicalRetirementDenial::Waiting
        )
    );
    assert_eq!(receipt.bytes_released(), 0);
    let hold = hold_all_but_one_byte(&serving);
    checkpoint(&serving, 0x91);
    let blobs = serving.blobs().unwrap();
    let retirement = blobs
        .continue_reclaim_retirement(&mut receipt, retirement_budget())
        .unwrap();
    assert_eq!(
        retirement,
        worth_store::physical_runtime::BlobReclaimRetirement::Pending(
            worth_store::physical_runtime::PhysicalRetirementDenial::Waiting
        ),
        "under saturation the release must wait for its foreground write allocation"
    );
    assert_eq!(receipt.bytes_released(), 0);

    // Fund the small release candidate while keeping the rest of the pool held.
    let retained = std::num::NonZeroU64::new(hold.bytes() - (1 << 20)).unwrap();
    drop(hold);
    let hold = serving
        .certification_physical_residency()
        .admit_operation_scope(
            worth_store::physical_runtime::PhysicalOperationAllocationScope::ForegroundRead,
            retained,
        )
        .unwrap();
    let retirement = blobs
        .continue_reclaim_retirement(&mut receipt, retirement_budget())
        .unwrap();
    assert!(
        receipt.bytes_released() > 0,
        "retirement must release a displaced extent while the foreign hold is live: {retirement:?}"
    );
    drop(hold);
    serving.close();
}
