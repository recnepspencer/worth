//! Checkpoint staging that never finalizes, aborted or interrupted by a
//! reopen, leaves the previous checkpoint untouched and its chunks released;
//! bad chunks and a session of an earlier incarnation are refused.
use super::*;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use worth_store::physical_runtime::{
    AnchoredRecordMemberLocator, AnchoredRecordPublicationFailure as Failure,
    AnchoredRecordStagingRefusal, PhysicalRecordOpen, RecordByteLimit, RecordReadDenial,
    RecordReadLimits, ServingPhysicalRuntime,
};
use worth_store_ordered_journal::facade::{
    OrderedJournalRegistry, RELATIONAL_BRANCH_TRANSITIONS, RELATIONAL_CANONICAL_COMMITS,
};
use worth_store_testkit_store::physical_record_journeys as physical;

const CHUNK: usize = 512 << 10;

fn anchor() -> AnchoredRecordName {
    AnchoredRecordName::new("home.checkpoint").unwrap()
}

fn deadline() -> PhysicalMutationDeadline {
    PhysicalMutationDeadline::after_milliseconds(60_000).unwrap()
}

fn chunk(seed: u8) -> (Key, ExecutionImmutableBytes) {
    let bytes = (0..CHUNK)
        .map(|at| seed.wrapping_mul(29).wrapping_add((at % 239) as u8))
        .collect::<Vec<_>>();
    let locator = Key {
        sha256: Sha256::digest(&bytes).into(),
        length: bytes.len() as u64,
    };
    let bytes = ExecutionImmutableBytes::from_external_bytes(Arc::new(bytes.into_boxed_slice()));
    (locator, bytes)
}

fn reopen(root: &std::path::Path) -> ServingPhysicalRuntime {
    let (format, _, access) = physical::configuration();
    let media = physical::media(root);
    let registry = OrderedJournalRegistry::declare(
        3,
        &[RELATIONAL_CANONICAL_COMMITS, RELATIONAL_BRANCH_TRANSITIONS],
        &["home.checkpoint"],
    )
    .unwrap();
    let admission = PhysicalRecordOpen::new(format, access, physical::durability(&media))
        .with_journal_registry(registry);
    physical::success(media.open_record_store(admission))
}

/// Publishes the previous checkpoint and returns its locators.
fn publish_previous(serving: &ServingPhysicalRuntime) -> Vec<AnchoredRecordMemberLocator> {
    let (locator, bytes) = chunk(90);
    let records = serving.anchored_records().unwrap();
    let publication = AnchoredRecordPublication::new(
        anchor(),
        0,
        b"previous checkpoint".to_vec(),
        worth_store_testkit_store::fixture::placement(),
        deadline(),
    )
    .with_members(vec![AnchoredRecordMember::SharedIsolated {
        key: locator.sha256,
        bytes,
    }]);
    records.publish(publication).unwrap().members().to_vec()
}

fn begin(serving: &ServingPhysicalRuntime) -> RelationalCheckpointStaging {
    let records = serving.anchored_records().unwrap();
    RelationalCheckpointStaging::begin(
        &records,
        anchor(),
        1,
        worth_store_testkit_store::fixture::placement(),
        deadline(),
    )
    .unwrap()
}

/// Stages two chunks and returns the records the Store placed them in.
fn stage_two(
    serving: &ServingPhysicalRuntime,
    staging: &mut RelationalCheckpointStaging,
) -> Vec<worth_store::physical_runtime::PhysicalRecordId> {
    let records = serving.anchored_records().unwrap();
    let (locator, bytes) = chunk(1);
    staging
        .stage_member(&records, locator, bytes, None)
        .unwrap();
    let (locator, bytes) = chunk(2);
    staging
        .stage_isolated_chunk(&records, locator, bytes, None)
        .unwrap();
    staging
        .staged
        .values()
        .map(|member| member.transport().unwrap().locator().record())
        .collect()
}

fn routed(
    serving: &ServingPhysicalRuntime,
    record: worth_store::physical_runtime::PhysicalRecordId,
) -> bool {
    let limits = RecordReadLimits::new(RecordByteLimit::new(u32::MAX).unwrap());
    match serving.records().unwrap().open(record, limits) {
        Ok(_) => true,
        Err(error) => {
            assert_eq!(error.denial(), RecordReadDenial::RecordNotFound);
            false
        }
    }
}

fn assert_previous_untouched(
    serving: &ServingPhysicalRuntime,
    previous: &[AnchoredRecordMemberLocator],
) {
    let records = serving.anchored_records().unwrap();
    let current = records.read(anchor(), 1 << 20).unwrap().unwrap();
    assert_eq!(current.version().generation(), 1);
    assert_eq!(current.bytes(), b"previous checkpoint");
    assert_eq!(current.members(), previous);
    let (_, bytes) = chunk(90);
    assert_eq!(
        records.read_member(anchor(), previous[0], 1 << 20).unwrap(),
        bytes.bytes()
    );
}

#[test]
fn an_aborted_checkpoint_staging_releases_its_chunks_and_keeps_the_previous_checkpoint() {
    let directory = tempfile::tempdir().unwrap();
    let serving = crate::cold_source::test_store::initialize(directory.path());
    let previous = publish_previous(&serving);
    let mut staging = begin(&serving);
    let staged = stage_two(&serving, &mut staging);
    assert_eq!(staging.staged_chunks().len(), 2);
    let records = serving.anchored_records().unwrap();
    let (locator, bytes) = chunk(3);
    let short = Key {
        length: locator.length + 1,
        ..locator
    };
    assert!(matches!(
        staging.stage_isolated_chunk(&records, short, bytes.clone(), None),
        Err(RelationalCheckpointStagingDenial::LengthMismatch)
    ));
    let (other, _) = chunk(4);
    let forged = Key {
        sha256: other.sha256,
        ..locator
    };
    assert!(matches!(
        staging.stage_isolated_chunk(&records, forged, bytes, None),
        Err(RelationalCheckpointStagingDenial::Store(
            Failure::MemberKeyMismatch { .. }
        ))
    ));
    assert!(staged.iter().all(|record| routed(&serving, *record)));
    staging.abort(&records).unwrap();
    assert!(staged.iter().all(|record| !routed(&serving, *record)));
    assert_previous_untouched(&serving, &previous);
}

#[test]
fn a_reopen_before_finalization_keeps_the_previous_checkpoint_and_reclaims_staged_chunks() {
    let directory = tempfile::tempdir().unwrap();
    let serving = crate::cold_source::test_store::initialize(directory.path());
    let previous = publish_previous(&serving);
    let mut stale = begin(&serving);
    let staged = stage_two(&serving, &mut stale);
    drop(serving.abort());

    let serving = reopen(directory.path());
    assert_previous_untouched(&serving, &previous);
    let records = serving.anchored_records().unwrap();
    let (locator, bytes) = chunk(5);
    assert!(matches!(
        stale.stage_isolated_chunk(&records, locator, bytes, None),
        Err(RelationalCheckpointStagingDenial::Store(Failure::Staging(
            AnchoredRecordStagingRefusal::ForeignSession
        )))
    ));
    assert!(staged.iter().all(|record| routed(&serving, *record)));
    let staging = begin(&serving);
    assert!(
        staged.iter().all(|record| !routed(&serving, *record)),
        "the first staging after reopen releases the earlier incarnation's chunks"
    );
    assert_previous_untouched(&serving, &previous);
    drop((staging, stale));
}

#[test]
fn a_finalized_checkpoint_retains_permanent_and_isolated_members_across_reopen() {
    let directory = tempfile::tempdir().unwrap();
    let serving = crate::cold_source::test_store::initialize(directory.path());
    publish_previous(&serving);
    let mut staging = begin(&serving);
    stage_two(&serving, &mut staging);
    let [permanent, isolated] = [chunk(1).0, chunk(2).0];
    let members = [permanent, isolated].map(|key| AnchoredRecordMember::Staged {
        member: staging.staged[&key].transport().unwrap().clone(),
    });
    let records = serving.anchored_records().unwrap();
    let publication = AnchoredRecordPublication::new(
        anchor(),
        1,
        b"next checkpoint".to_vec(),
        worth_store_testkit_store::fixture::placement(),
        deadline(),
    )
    .with_members(members.into());
    let published = staging.finalize(&records, publication).unwrap();
    drop(serving.close());

    let serving = reopen(directory.path());
    let records = serving.anchored_records().unwrap();
    let checkpoint = records.read(anchor(), 1 << 20).unwrap().unwrap();
    assert_eq!(checkpoint.version().generation(), 2);
    assert_eq!(checkpoint.bytes(), b"next checkpoint");
    assert_eq!(checkpoint.members(), published.members());
    for (seed, member) in [1, 2].into_iter().zip(checkpoint.members()) {
        assert_eq!(
            records.read_member(anchor(), *member, 1 << 20).unwrap(),
            chunk(seed).1.bytes()
        );
    }
}
