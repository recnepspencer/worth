use std::path::Path;

use worth_store_inspect::{InspectedRecord, StoreInspection, DEFAULT_MEMORY_MB};
use worth_store_physical_format::{
    BlobRecordKind, CurrentPhysicalRecordPlacement, PersistedRecordIdentity,
    SelectedRecordContentClass,
};

pub(crate) fn inspect(root: &Path) -> StoreInspection {
    StoreInspection::open(root, DEFAULT_MEMORY_MB)
        .unwrap_or_else(|error| panic!("inspect {}: {error}", root.display()))
}

pub(crate) fn selected_record(
    inspection: &StoreInspection,
    identity: PersistedRecordIdentity,
) -> InspectedRecord {
    inspection
        .read_record(identity)
        .unwrap_or_else(|error| panic!("read selected {identity:?}: {error}"))
        .unwrap_or_else(|| panic!("record {identity:?} must be selected"))
}

pub(crate) fn selected_blobs(root: &Path) -> Vec<(CurrentPhysicalRecordPlacement, BlobRecordKind)> {
    let mut blobs = Vec::new();
    inspect(root)
        .visit_record_checks(|placement, outcome| {
            if let SelectedRecordContentClass::Blob(kind) = placement.content_class() {
                outcome.unwrap_or_else(|error| {
                    panic!("selected {kind:?} {:?}: {error}", placement.record())
                });
                blobs.push((placement, kind));
            }
        })
        .expect("traverse selected record routes");
    blobs
}

pub(crate) fn assert_blob_counts(root: &Path, expected: &[(BlobRecordKind, usize)]) {
    let blobs = selected_blobs(root);
    for &(kind, count) in expected {
        assert_eq!(
            blobs.iter().filter(|(_, actual)| *actual == kind).count(),
            count,
            "selected {kind:?} count"
        );
    }
}

pub(crate) fn assert_record_damaged(
    inspection: &StoreInspection,
    identity: PersistedRecordIdentity,
    subject: &str,
) {
    let denial = inspection.read_record(identity).unwrap_err();
    assert_eq!(
        denial.kind(),
        worth_store_inspect::InspectionDenialKind::DamagedArtifact
    );
    assert_eq!(denial.subject(), subject);
}

pub(crate) fn selected_catalog(inspection: &StoreInspection) -> PersistedRecordIdentity {
    use worth_store_physical_format::{DerivedFamilyRootDirectoryV1, DurableArtifactFamilyId};

    let binding = inspection
        .root_manifest()
        .derived_family_directory()
        .expect("selected directory");
    let directory = selected_record(inspection, binding.directory_record());
    DerivedFamilyRootDirectoryV1::decode(&directory.bytes)
        .unwrap()
        .find(DurableArtifactFamilyId::BlobCatalog)
        .expect("selected blob catalog")
}
