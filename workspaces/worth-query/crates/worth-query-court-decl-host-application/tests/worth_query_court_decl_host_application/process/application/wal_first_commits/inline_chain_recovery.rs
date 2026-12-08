//! A WAL-first chain's later members allocate inline pages from roots
//! committed in memory above the selected one. Recovery admits those fresh
//! targets for every generation the chain can reach: a segment the chain
//! opened and then appended to again, and a segment opened by an inline
//! rollover in the middle of the chain.
use super::{append, completed, issue_key, open, payload, payload_of, prepare_batch_with_key};
use crate::media_case::with_world_serving;
use std::collections::BTreeSet;
use std::path::Path;
use worth_execution::ExecutionRequest;
use worth_query_testkit_application_oracle::facade::world_home::WorldHomeFixture;
use worth_store::physical_runtime::{
    PhysicalMutationPreparationSuccess, PhysicalRecordFormatDeclaration, ServingPhysicalRuntime,
};
use worth_store_application::StoreCommitDurability;
use worth_store_physical_format::PersistedRecordIdentity;

const DURABILITY: StoreCommitDurability = StoreCommitDurability::StrictFullSync;

type Acknowledged = Vec<(u32, PersistedRecordIdentity)>;

/// The payload byte of commit `index`.
fn step(index: u32) -> u8 {
    (index % 251) as u8
}

/// Appends commit `index` under its own idempotency material.
fn append_indexed(
    serving: &ServingPhysicalRuntime,
    index: u32,
    bytes: usize,
) -> PersistedRecordIdentity {
    let mut material = [0x5a; 32];
    material[..4].copy_from_slice(&index.to_le_bytes());
    append(serving, material, &payload(step(index), bytes)).persisted_records()[0]
}

fn commit_range(
    home: &WorldHomeFixture,
    indexes: std::ops::Range<u32>,
    bytes: usize,
) -> Acknowledged {
    with_world_serving(home, |serving| {
        indexes
            .map(|index| (index, append_indexed(serving, index, bytes)))
            .collect()
    })
}

/// `(segment, generation)` of every inline page file under the Home.
fn inline_generations(location: &Path) -> BTreeSet<(String, String)> {
    fn collect(directory: &Path, found: &mut BTreeSet<(String, String)>) {
        for entry in std::fs::read_dir(directory).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect(&path, found);
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some((segment, generation)) = name
                .strip_suffix(".pages")
                .and_then(|name| name.strip_prefix("segment-"))
                .and_then(|name| name.split_once('-'))
            {
                found.insert((segment.to_owned(), generation.to_owned()));
            }
        }
    }
    let mut found = BTreeSet::new();
    collect(location, &mut found);
    found
}

fn segments(generations: &BTreeSet<(String, String)>) -> BTreeSet<String> {
    generations
        .iter()
        .map(|(segment, _)| segment.clone())
        .collect()
}

/// Crashes `home` (no checkpoint, no close), recovers it and checks every
/// acknowledged record, then commits once more on the recovered chain and
/// checks it all again after a clean reopen. Returns the segments of the
/// inline page files recovery wrote: the unpublished suffix it replayed.
fn crash_and_recover(
    location: &Path,
    home: WorldHomeFixture,
    acknowledged: &Acknowledged,
    bytes: usize,
) -> BTreeSet<String> {
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let at_crash = inline_generations(location);
    drop(home);
    let home = open(location, DURABILITY, false, &execution);
    // Recovery published the replayed chain before serving resumed.
    let replayed = segments(
        &inline_generations(location)
            .difference(&at_crash)
            .cloned()
            .collect(),
    );
    let next = acknowledged.last().map_or(0, |(index, _)| index + 1);
    let next_record = with_world_serving(&home, |serving| {
        for (index, record) in acknowledged {
            assert_eq!(
                payload_of(serving, *record),
                Some(payload(step(*index), bytes)),
                "acknowledged commit {index} survives the crash"
            );
        }
        append_indexed(serving, next, bytes)
    });
    crate::durable_run::world::close(home, &execution);
    let home = open(location, DURABILITY, false, &execution);
    with_world_serving(&home, |serving| {
        for (index, record) in acknowledged {
            assert_eq!(
                payload_of(serving, *record),
                Some(payload(step(*index), bytes))
            );
        }
        assert_eq!(
            payload_of(serving, next_record),
            Some(payload(step(next), bytes))
        );
    });
    crate::durable_run::world::close(home, &execution);
    replayed
}

/// Bytes just under the extent threshold: two such records never share a
/// page, so every commit adds a fresh page.
fn page_record_bytes() -> (usize, u32) {
    let declaration = PhysicalRecordFormatDeclaration::builder().admit().unwrap();
    let page_bytes = declaration.page_size().bytes() as usize;
    let pages = worth_store_physical_format::maximum_segment_manifest_pages(declaration);
    (page_bytes / 2 - 8, pages)
}

#[test]
fn a_chain_that_reappends_to_its_own_fresh_segment_before_any_checkpoint_recovers() {
    let (bytes, _) = page_record_bytes();
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("fresh-segment-reappend");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let home = open(&location, DURABILITY, true, &execution);
    // The selected root has no inline segment: the chain opens one and each
    // later commit writes a newer generation of it.
    let acknowledged = commit_range(&home, 0..4, bytes);
    assert!(
        inline_generations(&location).is_empty(),
        "no inline segment reached media before the crash"
    );
    let replayed = crash_and_recover(&location, home, &acknowledged, bytes);
    assert_eq!(
        replayed.len(),
        1,
        "the recovered chain lives in the one segment it opened"
    );
}

#[test]
fn a_chain_that_rolls_over_to_a_new_inline_segment_mid_chain_recovers() {
    let (bytes, pages) = page_record_bytes();
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("mid-chain-rollover");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let home = open(&location, DURABILITY, true, &execution);
    // The first commit opens a segment; the second carries a segment's worth
    // of one-page records, so it fills that segment and opens the next; the
    // last two append to the segment the chain opened. No checkpoint runs.
    let mut acknowledged = commit_range(&home, 0..1, bytes);
    let batch = (1..=pages).collect::<Vec<_>>();
    let payloads = batch
        .iter()
        .map(|index| payload(step(*index), bytes))
        .collect::<Vec<_>>();
    let records = with_world_serving(&home, |serving| {
        let key = issue_key(serving, [0xb7; 32]);
        let slices = payloads.iter().map(Vec::as_slice).collect::<Vec<_>>();
        match prepare_batch_with_key(serving, key, &slices) {
            PhysicalMutationPreparationSuccess::Prepared(prepared) => {
                completed(prepared.execute()).persisted_records().to_vec()
            }
            _ => panic!("a fresh batch append prepares"),
        }
    });
    assert_eq!(records.len(), batch.len());
    acknowledged.extend(batch.into_iter().zip(records));
    acknowledged.extend(commit_range(&home, pages + 1..pages + 3, bytes));
    assert!(
        inline_generations(&location).is_empty(),
        "nothing published the chain before the crash"
    );
    let replayed = crash_and_recover(&location, home, &acknowledged, bytes);
    assert_eq!(
        replayed.len(),
        2,
        "the unpublished chain spans an inline segment rollover: {replayed:?}"
    );
}
