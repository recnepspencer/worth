use std::{
    fs,
    num::{NonZeroU16, NonZeroU32, NonZeroU64},
    path::PathBuf,
};

use sha2::{Digest, Sha256};
use worth_proof::{AdmittedBlobReleaseProof, TransitionOutcome};
use worth_store_physical_format::{
    wal::{inspect_verified_wal_segment, WalSegmentArtifactIdentity},
    ReleaseCustodyHeadKeyV1,
};

use super::restore_artifacts;
use crate::physical_runtime::recovery::tests::{
    blob::blob_scope,
    fixture::{artifact_snapshot, read_record, Selection},
    Home,
};
use crate::physical_runtime::{
    BlobCheckpointLimit, BlobChunkSize, BlobIngestDeclaration, BlobReadLimits,
    BlobReclaimDisposition, BlobReclaimLimits, BlobReclaimReceipt, BlobReclaimRequest,
    BlobReclaimRetirement, BlobReclaimRetirementBudget, BlobTerminalHeadRetirementRequest,
    PhysicalCheckpointDeadline, PhysicalCheckpointIdempotencyKey, PhysicalCheckpointOutcome,
    PhysicalCheckpointRequest, PhysicalMutationDeadline, PhysicalOpenMode, ServingPhysicalRuntime,
};

#[test]
fn released_blob_replays_its_drop_and_reopens_the_published_release_head() {
    let ReleasedBlob {
        home,
        writer,
        key,
        source,
        wal,
        segment,
        ..
    } = release_blob(false);
    drop(writer);

    // The selected custody head is recoverable without a checkpoint.
    let selected_open = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(selected_open.report.replayed_wal_frames, 0);
    assert!(head_is_terminal(&selected_open.runtime, key));
    drop(selected_open);

    let bytes = fs::read(&wal).unwrap();
    assert!(inspect_verified_wal_segment(segment, &bytes).is_ok());
    restore_artifacts(&home, source, &wal);
    fs::write(wal, bytes).unwrap();
    let recovered = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(recovered.report.replayed_wal_frames, 3);
    let selected = recovered.runtime.recovery_publication().recovery_base().0;
    assert!(selected.release_custody_head_root().is_some());
    assert!(head_is_terminal(&recovered.runtime, key));
    assert!(recovered
        .runtime
        .blobs()
        .unwrap()
        .resolve_publication(
            key.object(),
            key.generation(),
            &blob_scope(),
            BlobReadLimits::new(NonZeroU64::new(512).unwrap()),
        )
        .is_err());
    checkpoint(&recovered.runtime, 0xA0);
    drop(recovered);

    let reopened = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(reopened.report.replayed_wal_frames, 0);
    assert_eq!(
        reopened
            .runtime
            .recovery_publication()
            .recovery_base()
            .0
            .release_custody_head_root(),
        selected.release_custody_head_root()
    );
    assert!(head_is_terminal(&reopened.runtime, key));
}

struct ReleasedBlob {
    home: Home,
    writer: ServingPhysicalRuntime,
    key: ReleaseCustodyHeadKeyV1,
    source: std::collections::BTreeMap<PathBuf, Option<Vec<u8>>>,
    wal: PathBuf,
    segment: WalSegmentArtifactIdentity,
    proof: AdmittedBlobReleaseProof,
    receipt: BlobReclaimReceipt,
    limits: BlobReclaimLimits,
    deadline: PhysicalMutationDeadline,
}

fn release_blob(expire_declaration: bool) -> ReleasedBlob {
    let home = Home::new();
    let writer = home.open(PhysicalOpenMode::CreateNew).unwrap().runtime;
    let blobs = writer.blobs().unwrap();
    let scope = blob_scope();
    let scan = NonZeroU64::new(512).unwrap();
    let limits = BlobReadLimits::new(scan);
    let deadline = PhysicalMutationDeadline::after_milliseconds(30_000).unwrap();
    let object = blobs.issue_object_id(limits).unwrap();
    const CHUNK: u64 = 64 * 1024;
    let declaration = BlobIngestDeclaration::new(
        object,
        BlobChunkSize::from_bytes(CHUNK).unwrap(),
        CHUNK * 2,
        &scope,
        BlobCheckpointLimit::bounded_horizon(1).unwrap(),
        deadline,
    )
    .unwrap();
    let mut ingest = blobs
        .begin_ingest(declaration, home.placement, CHUNK, limits)
        .unwrap();
    ingest.push(&vec![11; CHUNK as usize]).unwrap();
    ingest.push(&vec![50; CHUNK as usize]).unwrap();
    let published = ingest.finish().unwrap();
    let sequence = published.generation().sequence();
    writer.publish_committed_backlog().unwrap();
    let selected = writer
        .records()
        .unwrap()
        .selected_latest_blob_publication()
        .unwrap();
    let store = writer.store_identity();
    let publication_digest = Sha256::digest(read_record(&writer, selected.record())).into();
    let proof = || {
        AdmittedBlobReleaseProof::certification_admit(
            store.bytes(),
            object.bytes(),
            sequence,
            selected.record().allocation_epoch(),
            selected.record().ordinal(),
            publication_digest,
            [1; 32],
        )
        .unwrap()
    };
    let reclaim_limits = BlobReclaimLimits::new(
        scan,
        NonZeroU64::new(8 << 20).unwrap(),
        NonZeroU16::new(32).unwrap(),
    )
    .unwrap();
    let key = ReleaseCustodyHeadKeyV1::new(object.bytes(), sequence).unwrap();
    if expire_declaration {
        for seed in [0xA0, 0xA1] {
            checkpoint(&writer, seed);
        }
    }
    let source = artifact_snapshot(home.path());
    let (segment, wal) = home.wal().pop().unwrap();
    let pause = writer.certification_try_pause_retirement().unwrap();
    let released = blobs
        .reclaim(BlobReclaimRequest::released(
            proof(),
            home.placement,
            deadline,
            reclaim_limits,
        ))
        .unwrap()
        .wait()
        .unwrap();
    assert_eq!(released.disposition(), BlobReclaimDisposition::Dropped);
    assert!(!released.dropped_records().is_empty());
    drop(pause);
    ReleasedBlob {
        home,
        writer,
        key,
        source,
        wal,
        segment,
        proof: proof(),
        receipt: released,
        limits: reclaim_limits,
        deadline,
    }
}

#[test]
fn terminal_head_retirement_replays_from_the_attested_checkpoint() {
    let ReleasedBlob {
        home,
        writer,
        key,
        proof,
        mut receipt,
        limits,
        deadline,
        ..
    } = release_blob(true);
    let blobs = writer.blobs().unwrap();
    for _ in 0..32 {
        if receipt.retirement() == BlobReclaimRetirement::Completed {
            break;
        }
        blobs
            .continue_reclaim_retirement(
                &mut receipt,
                BlobReclaimRetirementBudget::new(NonZeroU32::new(64).unwrap(), deadline),
            )
            .unwrap();
    }
    assert_eq!(receipt.retirement(), BlobReclaimRetirement::Completed);
    assert!(head_is_terminal(&writer, key));
    let selection = Selection::capture(&home);
    let retired = blobs
        .retire_terminal_head(BlobTerminalHeadRetirementRequest::new(
            proof,
            home.placement,
            deadline,
            limits,
        ))
        .unwrap();
    assert!(retired.head_tree_emptied());
    drop(writer);

    // Keep the actual root-only WAL member and published candidate files,
    // leaving the checkpoint-attested head selected at the crash boundary.
    selection.restore();
    let recovered = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(recovered.report.replayed_wal_frames, 1);
    assert_eq!(
        recovered.report.recovered_generation,
        retired.result_root_generation()
    );
    assert!(!head_is_terminal(&recovered.runtime, key));
    drop(recovered);
    let clean = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(clean.report.replayed_wal_frames, 0);
    assert!(!head_is_terminal(&clean.runtime, key));
}

fn head_is_terminal(runtime: &ServingPhysicalRuntime, key: ReleaseCustodyHeadKeyV1) -> bool {
    let reader = runtime.records().unwrap();
    runtime
        .selected_release_head_for_root(reader.protected_root(), key)
        .unwrap()
        .head()
        .is_some_and(|head| head.terminal())
}

fn checkpoint(runtime: &ServingPhysicalRuntime, seed: u8) {
    let request = PhysicalCheckpointRequest::fuzzy(
        PhysicalCheckpointIdempotencyKey::new([seed; 32]),
        PhysicalCheckpointDeadline::after_milliseconds(30_000).unwrap(),
    );
    let TransitionOutcome::Success(handle) = runtime.checkpoints().start(request).into_raw() else {
        panic!("checkpoint must start")
    };
    assert!(matches!(
        handle.wait(),
        PhysicalCheckpointOutcome::Completed(_)
    ));
}
