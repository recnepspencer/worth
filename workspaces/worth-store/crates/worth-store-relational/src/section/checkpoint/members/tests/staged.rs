//! Staged isolated chunks: staged one at a time under a memory ceiling below
//! three chunks, adopted by the checkpoint transport without a copy or a
//! rewrite, and carried unchanged into the next checkpoint.
use super::super::super::RelationalCheckpointStaging;
use super::*;
use worth_store::physical_runtime::{
    AnchoredRecordName, AnchoredRecordPublication, PhysicalMutationDeadline, RecordByteLimit,
    RecordReadDenial, RecordReadLimits, ServingPhysicalRuntime,
};

const CHUNK: usize = 2 * MIB;

fn anchor() -> AnchoredRecordName {
    AnchoredRecordName::new("home.checkpoint").unwrap()
}

fn deadline() -> PhysicalMutationDeadline {
    PhysicalMutationDeadline::after_milliseconds(60_000).unwrap()
}

fn begin(serving: &ServingPhysicalRuntime, generation: u64) -> RelationalCheckpointStaging {
    let records = serving.anchored_records().unwrap();
    RelationalCheckpointStaging::begin(
        &records,
        anchor(),
        generation,
        worth_store_testkit_store::fixture::placement(),
        deadline(),
    )
    .unwrap()
}

/// Serializes one chunk into request-funded bytes and stages it; the chunk's
/// bytes and their charge are gone once staging returns.
fn stage_chunk(
    serving: &ServingPhysicalRuntime,
    staging: &mut RelationalCheckpointStaging,
    execution: ExecutionRequest<'_, '_>,
    seed: u8,
) -> Key {
    let RelationalCheckpointMember::New { locator, bytes } = funded(execution, seed, CHUNK) else {
        unreachable!("fixture chunks are new");
    };
    let records = serving.anchored_records().unwrap();
    if seed.is_multiple_of(2) {
        staging
            .stage_member(&records, locator, bytes, None)
            .unwrap();
    } else {
        staging
            .stage_isolated_chunk(&records, locator, bytes, None)
            .unwrap();
    }
    locator
}

fn publication(generation: u64, members: Vec<AnchoredRecordMember>) -> AnchoredRecordPublication {
    AnchoredRecordPublication::new(
        anchor(),
        generation,
        b"checkpoint section".to_vec(),
        worth_store_testkit_store::fixture::placement(),
        deadline(),
    )
    .with_members(members)
}

/// Streams a published member through the protected root with bounded
/// scratch and compares it with the fixture's content generator.
fn assert_streams(
    serving: &ServingPhysicalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    key: Key,
    seed: u8,
) {
    let records = serving.anchored_records().unwrap();
    let reader = serving.records().unwrap();
    let membership = records
        .protected_membership_from(&reader, execution, anchor())
        .unwrap()
        .unwrap();
    let locator = membership.member(key.sha256, key.length).unwrap();
    let mut stream = records
        .open_protected_member(&reader, &membership, locator, key.length)
        .unwrap();
    let (mut scratch, mut expected) = (vec![0; 64 << 10], content(seed, key.length as usize));
    loop {
        let read = stream.read_next(&mut scratch).unwrap();
        if read == 0 {
            break;
        }
        assert!(scratch[..read]
            .iter()
            .all(|byte| Some(*byte) == expected.next()));
    }
    assert!(expected.next().is_none(), "the whole chunk streamed back");
}

fn routed(serving: &ServingPhysicalRuntime, locator: AnchoredRecordMemberLocator) -> bool {
    let limits = RecordReadLimits::new(RecordByteLimit::new(u32::MAX).unwrap());
    match serving.records().unwrap().open(locator.record(), limits) {
        Ok(_) => true,
        Err(error) => {
            assert_eq!(error.denial(), RecordReadDenial::RecordNotFound);
            false
        }
    }
}

#[test]
fn sixteen_chunks_stage_one_at_a_time_under_a_ceiling_below_three_chunks() {
    let directory = tempfile::tempdir().unwrap();
    let serving = crate::cold_source::test_store::initialize(directory.path());
    let ceiling = (2 * CHUNK + CHUNK / 2) as u64;
    let (host, budget) = serial(Some(ceiling));
    let execution = &ExecutionRequest::serial(&host);
    let mut staging = begin(&serving, 0);
    let mut chunks = Vec::new();
    for seed in 0..16 {
        chunks.push(stage_chunk(&serving, &mut staging, *execution, seed));
        assert_eq!(
            budget.charged_memory_bytes(),
            0,
            "chunk {seed}: staging released its bytes before the next chunk"
        );
    }
    assert!(16 * CHUNK as u64 > 3 * ceiling);

    // Work's capture lists staged chunks as placed members it does not hold.
    let mut members = chunks
        .iter()
        .map(|locator| RelationalCheckpointMember::Placed { locator: *locator })
        .collect::<Vec<_>>();
    members.extend([funded(*execution, 40, 97), funded(*execution, 41, 64 << 10)]);
    let (transported, memory) = transport(
        &members,
        &[],
        std::iter::empty(),
        (&[], staging.chunks()),
        execution,
    )
    .unwrap();
    assert_eq!(
        memory.as_ref().map(|memory| memory.bytes()),
        Some(table(18))
    );
    let staged = transported
        .iter()
        .filter(|member| matches!(member, AnchoredRecordMember::Staged { .. }))
        .count();
    assert_eq!(staged, 16);
    let records = serving.anchored_records().unwrap();
    let published = staging
        .finalize(&records, publication(0, transported))
        .unwrap();
    drop((memory, members));
    let mut canonical = chunks.clone();
    canonical.extend([
        Key {
            sha256: Sha256::digest(content(40, 97).collect::<Vec<_>>()).into(),
            length: 97,
        },
        Key {
            sha256: Sha256::digest(content(41, 64 << 10).collect::<Vec<_>>()).into(),
            length: 64 << 10,
        },
    ]);
    canonical.sort();
    let listed = published
        .members()
        .iter()
        .map(|locator| Key {
            sha256: locator.sha256(),
            length: locator.length(),
        })
        .collect::<Vec<_>>();
    assert_eq!(
        listed, canonical,
        "the value lists every member in locator order"
    );
    for (seed, key) in (0..16).zip(&chunks) {
        assert_streams(&serving, execution, *key, seed);
    }
    assert!(budget.charged_memory_bytes() < ceiling);
}

#[test]
fn a_later_checkpoint_carries_unchanged_chunks_and_adopts_only_restaged_ones() {
    let directory = tempfile::tempdir().unwrap();
    let serving = crate::cold_source::test_store::initialize(directory.path());
    let (host, budget) = serial(None);
    let execution = &ExecutionRequest::serial(&host);
    let records = serving.anchored_records().unwrap();
    let mut first = begin(&serving, 0);
    let chunks = (0..4)
        .map(|seed| stage_chunk(&serving, &mut first, *execution, seed))
        .collect::<Vec<_>>();
    let ordinary = funded(*execution, 9, 97);
    let mut members = chunks
        .iter()
        .map(|locator| RelationalCheckpointMember::Placed { locator: *locator })
        .collect::<Vec<_>>();
    members.push(ordinary.clone());
    let (transported, _memory) = transport(
        &members,
        &[],
        std::iter::empty(),
        (&[], first.chunks()),
        execution,
    )
    .unwrap();
    let previous = first
        .finalize(&records, publication(0, transported))
        .unwrap()
        .membership()
        .clone()
        .into_members();
    let replaced = *previous
        .iter()
        .find(|locator| locator.sha256() == chunks[1].sha256)
        .unwrap();

    let mut second = begin(&serving, 1);
    let dirty = stage_chunk(&serving, &mut second, *execution, 20);
    let charged = budget.charged_memory_bytes();
    let next = [chunks[0], dirty, chunks[2], chunks[3]]
        .into_iter()
        .map(|locator| match locator == dirty {
            true => RelationalCheckpointMember::Placed { locator },
            false => RelationalCheckpointMember::Carried { locator },
        })
        .chain([ordinary])
        .collect::<Vec<_>>();
    let (transported, memory) = transport(
        &next,
        &[],
        std::iter::empty(),
        (&previous, second.chunks()),
        execution,
    )
    .unwrap();
    assert_eq!(memory.as_ref().map(|memory| memory.bytes()), Some(table(5)));
    assert_eq!(
        budget.charged_memory_bytes(),
        charged + table(5),
        "no payload is billed"
    );
    let kinds = transported
        .iter()
        .map(|member| matches!(member, AnchoredRecordMember::Staged { .. }))
        .filter(|staged| *staged)
        .count();
    assert_eq!(kinds, 1, "only the dirty chunk is adopted from staging");
    let published = second
        .finalize(&records, publication(1, transported))
        .unwrap();
    for locator in published.members() {
        if let Some(original) = previous.iter().find(|old| old.sha256() == locator.sha256()) {
            assert_eq!(original, locator, "a carried chunk keeps its record");
        }
    }
    assert!(
        !routed(&serving, replaced),
        "the replaced chunk is released"
    );
    for (seed, key) in [(0, chunks[0]), (20, dirty), (2, chunks[2]), (3, chunks[3])] {
        assert_streams(&serving, execution, key, seed);
    }
}
