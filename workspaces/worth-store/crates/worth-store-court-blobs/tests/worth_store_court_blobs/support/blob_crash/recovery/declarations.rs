use std::path::Path;

use worth_store::physical_runtime::{
    AdmittedPhysicalDurabilityPolicy, MediaOwnedPhysicalRuntime, PhysicalOpenMode,
    PhysicalOpenOutcome, PhysicalRecordInitialization, PhysicalStore, RecoveryFailureReport,
    ServingPhysicalRuntime,
};
use worth_store_testkit_store::fixture::{configuration, durability, media};

pub(crate) fn open_for_recovery(
    root: &Path,
) -> Result<PhysicalOpenOutcome, Box<RecoveryFailureReport>> {
    open_with_durability(root, durability)
}

fn open_with_durability(
    root: &Path,
    admit: impl FnOnce(&MediaOwnedPhysicalRuntime) -> AdmittedPhysicalDurabilityPolicy,
) -> Result<PhysicalOpenOutcome, Box<RecoveryFailureReport>> {
    let (format, placement, access) = configuration();
    let media = media(root);
    let policy = admit(&media);
    let request = PhysicalRecordInitialization::new(format, placement, access, policy);
    PhysicalStore::open_or_recover(media, request, PhysicalOpenMode::OpenExisting).map_err(Box::new)
}

pub(crate) fn recover_store(root: &Path) -> ServingPhysicalRuntime {
    recover_with_durability(root, durability)
}

pub(crate) fn recover_with_durability(
    root: &Path,
    admit: impl FnOnce(&MediaOwnedPhysicalRuntime) -> AdmittedPhysicalDurabilityPolicy,
) -> ServingPhysicalRuntime {
    let opened = open_with_durability(root, admit)
        .unwrap_or_else(|failure| panic!("physical recovery refused: {failure:?}"));
    assert!(opened.report.blob_catalog_verified);
    opened.runtime
}

pub(crate) fn recover_closed_store(root: &Path) {
    // Release the lease without publishing a separate close checkpoint.
    drop(recover_store(root));
}
