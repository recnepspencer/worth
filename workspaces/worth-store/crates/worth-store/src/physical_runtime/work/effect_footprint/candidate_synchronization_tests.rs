//! A committed-chain publication synchronizes every artifact it wrote into,
//! including a shared extent arena whose earlier ranges still serve committed
//! records to cold readers, such as a background checkpoint's journal reads.
//! The barrier and those reads must both admit, and so must the barriers of
//! one publication's distinct artifacts; every writer or removal of the
//! synchronized artifact, catalog replacement and namespace synchronization
//! still conflict with it.
use worth_store_physical_format::store_namespace::{
    ProposedStoreIdentity, StoreNamespaceIdentityRecord, StoreNamespaceVersion,
};
use worth_store_physical_format::{RecordArtifactFile, RecordFrameCoordinate};

use super::lowering::{lower_root, lower_scope};
use super::{
    PhysicalEffectAccess, PhysicalEffectAdmission, PhysicalEffectAdmissionDenial,
    PhysicalEffectFootprint, PhysicalEffectKey,
};
use crate::physical_runtime::work::{PhysicalRootPublicationWorkAction, PhysicalWorkScope};

const ARENA: RecordArtifactFile = RecordArtifactFile::ExtentArena { arena: 3 };
const OTHER_ARENA: RecordArtifactFile = RecordArtifactFile::ExtentArena { arena: 4 };

fn footprint(keys: Vec<PhysicalEffectKey>) -> PhysicalEffectFootprint {
    let store = StoreNamespaceIdentityRecord::new(
        StoreNamespaceVersion::CURRENT,
        ProposedStoreIdentity::from_nonzero_bytes([7; 16]).unwrap(),
    )
    .published_identity();
    PhysicalEffectFootprint::new(store, keys)
}

/// The scope a canonical cold record read declares for one committed frame.
fn cold_range_read(artifact: RecordArtifactFile, offset: u64) -> PhysicalEffectFootprint {
    let coordinate = RecordFrameCoordinate::new(artifact, offset, 12_288).unwrap();
    footprint(lower_scope(
        &PhysicalWorkScope::one(coordinate),
        PhysicalEffectAccess::Read,
    ))
}

/// The scope a canonical artifact-length read declares.
fn cold_metadata_read(artifact: RecordArtifactFile) -> PhysicalEffectFootprint {
    footprint(lower_scope(
        &PhysicalWorkScope::artifact(artifact),
        PhysicalEffectAccess::Read,
    ))
}

fn range_write(artifact: RecordArtifactFile, offset: u64) -> PhysicalEffectFootprint {
    let coordinate = RecordFrameCoordinate::new(artifact, offset, 4_096).unwrap();
    footprint(lower_scope(
        &PhysicalWorkScope::one(coordinate),
        PhysicalEffectAccess::Write,
    ))
}

fn removal(artifact: RecordArtifactFile) -> PhysicalEffectFootprint {
    footprint(lower_scope(
        &PhysicalWorkScope::artifact_removal(artifact),
        PhysicalEffectAccess::Write,
    ))
}

fn root_work(action: PhysicalRootPublicationWorkAction) -> PhysicalEffectFootprint {
    footprint(lower_root(action))
}

fn candidate_sync(artifact: RecordArtifactFile) -> PhysicalEffectFootprint {
    root_work(PhysicalRootPublicationWorkAction::SynchronizeCandidateArtifact { artifact })
}

/// Admits `held`, then reports whether `next` admits while it is held.
fn admits_beside(
    held: PhysicalEffectFootprint,
    next: PhysicalEffectFootprint,
) -> Result<(), PhysicalEffectAdmissionDenial> {
    let admission = PhysicalEffectAdmission::new(8);
    let _held = admission
        .admit(held)
        .expect("the first effect admits alone");
    admission.admit(next).map(drop)
}

#[test]
fn candidate_arena_synchronization_admits_beside_a_cold_committed_read_of_that_arena() {
    assert_eq!(
        admits_beside(cold_range_read(ARENA, 0), candidate_sync(ARENA)),
        Ok(())
    );
    assert_eq!(
        admits_beside(cold_metadata_read(ARENA), candidate_sync(ARENA)),
        Ok(())
    );
}

#[test]
fn cold_committed_read_admits_while_its_arena_synchronizes() {
    assert_eq!(
        admits_beside(candidate_sync(ARENA), cold_range_read(ARENA, 0)),
        Ok(())
    );
    assert_eq!(
        admits_beside(candidate_sync(ARENA), cold_metadata_read(ARENA)),
        Ok(())
    );
}

#[test]
fn candidate_synchronization_still_excludes_writers_and_removal_of_its_artifact() {
    let conflict = Err(PhysicalEffectAdmissionDenial::Conflict);
    assert_eq!(
        admits_beside(candidate_sync(ARENA), range_write(ARENA, 1 << 20)),
        conflict
    );
    assert_eq!(
        admits_beside(range_write(ARENA, 1 << 20), candidate_sync(ARENA)),
        conflict
    );
    assert_eq!(
        admits_beside(candidate_sync(ARENA), removal(ARENA)),
        conflict
    );
    assert_eq!(
        admits_beside(removal(ARENA), candidate_sync(ARENA)),
        conflict
    );
    // A writer of another artifact is not this barrier's concern.
    assert_eq!(
        admits_beside(candidate_sync(ARENA), range_write(OTHER_ARENA, 0)),
        Ok(())
    );
}

#[test]
fn candidate_synchronizations_of_distinct_artifacts_admit_beside_each_other() {
    assert_eq!(
        admits_beside(candidate_sync(ARENA), candidate_sync(OTHER_ARENA)),
        Ok(())
    );
    assert_eq!(
        admits_beside(candidate_sync(OTHER_ARENA), candidate_sync(ARENA)),
        Ok(())
    );
}

#[test]
fn catalog_replacement_and_namespace_synchronization_exclude_candidate_synchronization() {
    let conflict = Err(PhysicalEffectAdmissionDenial::Conflict);
    for step in [
        root_work(PhysicalRootPublicationWorkAction::ReplaceBootstrapCatalog),
        root_work(PhysicalRootPublicationWorkAction::SynchronizeParentNamespace),
    ] {
        assert_eq!(admits_beside(candidate_sync(ARENA), step.clone()), conflict);
        assert_eq!(admits_beside(step.clone(), candidate_sync(ARENA)), conflict);
        assert_eq!(admits_beside(step.clone(), step), conflict);
    }
}

#[test]
fn overlapping_committed_reads_and_writes_keep_their_relation() {
    let conflict = Err(PhysicalEffectAdmissionDenial::Conflict);
    assert_eq!(
        admits_beside(cold_range_read(ARENA, 0), cold_range_read(ARENA, 4_096)),
        Ok(())
    );
    assert_eq!(
        admits_beside(cold_range_read(ARENA, 0), range_write(ARENA, 4_096)),
        conflict
    );
    assert_eq!(
        admits_beside(cold_metadata_read(ARENA), range_write(ARENA, 1 << 20)),
        conflict
    );
    assert_eq!(
        admits_beside(cold_range_read(ARENA, 0), range_write(ARENA, 1 << 20)),
        Ok(())
    );
}
