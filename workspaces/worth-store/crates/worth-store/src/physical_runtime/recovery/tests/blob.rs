use std::{fs, num::NonZeroU64};

use worth_foundational::{
    aspects, AspectValue, ContractValidationInput, InternedString, ScalarAspectType,
};
use worth_proof::TransitionOutcome;
use worth_store_physical_format::{
    require_current_store_authority, StoreAspectAuthorityInput, StoreAspectBoundaryFact,
    StoreAspectIdentity, StorePhysicalAuthorityWitness, StorePhysicalBoundaryWitness,
    ROADMAP_2_ASPECT_NATIVE_GATE_SCOPE,
};

use super::Home;
use crate::physical_runtime::{
    AdmittedBlobScope, BlobCheckpointLimit, BlobChunkSize, BlobIngestDeclaration, BlobReadLimits,
    PhysicalMutationDeadline, PhysicalOpenMode, RecoveryOutcomeKind,
};

#[test]
fn multi_chunk_blob_reopens_from_retained_wal_and_discards_abandoned_staging() {
    recover_ingested_blob(false);
}

#[test]
fn rebuilt_blob_catalog_is_published_before_open_returns() {
    recover_ingested_blob(true);
}

fn recover_ingested_blob(interrupt_catalog: bool) {
    const CHUNK: usize = 64 * 1024;
    let home = Home::new();
    let writer = home.open(PhysicalOpenMode::CreateNew).unwrap().runtime;
    let records = home.path().join("families/records");
    let catalog = records.join("bootstrap.catalog");
    let genesis_catalog = fs::read(&catalog).unwrap();
    let genesis_selector = fs::read(records.join("root-current.selector")).unwrap();
    let bytes = [vec![17_u8; CHUNK], vec![188; CHUNK], vec![91; 63]].concat();
    let scope = blob_scope();
    let limits = BlobReadLimits::new(NonZeroU64::new(512).unwrap());
    let object;
    let generation;
    {
        let blobs = writer.blobs().unwrap();
        object = blobs.issue_object_id(limits).unwrap();
        let declaration = BlobIngestDeclaration::new(
            object,
            BlobChunkSize::from_bytes(CHUNK as u64).unwrap(),
            bytes.len() as u64,
            &scope,
            BlobCheckpointLimit::bounded_horizon(16).unwrap(),
            PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
        )
        .unwrap();
        let mut ingest = blobs
            .begin_ingest(declaration, home.placement, CHUNK as u64, limits)
            .unwrap();
        for chunk in bytes.chunks(CHUNK) {
            ingest.push(chunk).unwrap();
        }
        generation = ingest.finish().unwrap().generation().sequence();
    }
    let publication_generation = writer
        .records()
        .unwrap()
        .selected_latest_blob_publication()
        .unwrap()
        .root_generation();
    drop(writer);

    // Keep the real ingester's WAL bytes and candidate artifacts. Restore the
    // original publication point to model a crash before their selection.
    fs::write(&catalog, genesis_catalog).unwrap();
    fs::write(records.join("root-current.selector"), genesis_selector).unwrap();
    fs::remove_file(records.join("root-previous.selector")).unwrap();
    if interrupt_catalog {
        // Ingest waits for each single-member commit before starting another.
        // Keep the authoritative publication and interrupt its later index writes.
        let [(identity, file)] = home.wal().try_into().unwrap();
        let wal = fs::read(&file).unwrap();
        let segment =
            worth_store_physical_format::wal::inspect_verified_wal_segment(identity, &wal).unwrap();
        let published_frames = (publication_generation - 1) as usize;
        assert!(segment.frames().len() > published_frames);
        let cutoff = segment.frames()[..published_frames]
            .iter()
            .map(|frame| frame.encoded_bytes() as usize)
            .sum::<usize>();
        fs::write(file, &wal[..cutoff]).unwrap();
    }
    let pending = home
        .path()
        .join("staging/records/unreferenced-blob.pending");
    fs::write(&pending, b"unpublished chunk bytes").unwrap();

    let opened = std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn_scoped(scope, || home.open(PhysicalOpenMode::OpenExisting).unwrap())
            .unwrap()
            .join()
            .unwrap()
    });
    assert_eq!(opened.report.outcome, RecoveryOutcomeKind::ReplayedWalTail);
    assert!(opened.report.replayed_wal_frames > 0);
    assert!(opened.report.blob_catalog_verified);
    assert!(!pending.exists());
    let blobs = opened.runtime.blobs().unwrap();
    let published = blobs
        .resolve_publication(object.bytes(), generation, &scope, limits)
        .unwrap();
    let mut reader = blobs
        .read(published, &scope, 0, bytes.len() as u64, limits)
        .unwrap();
    let mut recovered = vec![0; bytes.len()];
    let mut offset = 0;
    while offset < recovered.len() {
        let read = reader.read_next(&mut recovered[offset..]).unwrap();
        assert_ne!(read, 0);
        offset += read;
    }
    assert_eq!(recovered, bytes);
    if interrupt_catalog {
        assert_eq!(
            opened.report.replayed_wal_frames,
            publication_generation - 1
        );
        assert!(opened.report.recovered_generation > publication_generation);
        let rebuilt = opened.report.recovered_generation;
        drop(reader);
        drop(opened);
        let clean = home.open(PhysicalOpenMode::OpenExisting).unwrap();
        assert_eq!(clean.report.recovered_generation, rebuilt);
        assert_eq!(clean.report.outcome, RecoveryOutcomeKind::CleanOpen);
        assert_eq!(clean.report.replayed_wal_frames, 0);
    }
}

pub(super) fn blob_scope() -> AdmittedBlobScope {
    let key = aspects()
        .vocabulary()
        .key("store.recovery.blob-scope")
        .unwrap();
    let contract = aspects()
        .contract()
        .for_key(key.clone())
        .identified_by(aspects().vocabulary().identity(1))
        .at_revision(aspects().vocabulary().revision(1))
        .scalar(ScalarAspectType::String);
    let TransitionOutcome::Success(value) =
        aspects()
            .validate()
            .against(&contract)
            .value(ContractValidationInput::from(AspectValue::String(
                InternedString::from("blob custody"),
            )))
    else {
        panic!("test blob custody value must validate")
    };
    let TransitionOutcome::Success(state) = aspects().authoritative_state().admit([value]) else {
        panic!("test blob custody state must admit")
    };
    let authority = StorePhysicalAuthorityWitness::for_aspect_native_boundary(
        ROADMAP_2_ASPECT_NATIVE_GATE_SCOPE,
    )
    .unwrap();
    let witness = StorePhysicalBoundaryWitness::from_physical_authority(authority).unwrap();
    let fact = StoreAspectBoundaryFact::from_admitted_state(
        StoreAspectIdentity::from_aspect_key(key),
        StoreAspectAuthorityInput::new(state, witness),
    )
    .unwrap();
    AdmittedBlobScope::admit(&require_current_store_authority(fact))
}
