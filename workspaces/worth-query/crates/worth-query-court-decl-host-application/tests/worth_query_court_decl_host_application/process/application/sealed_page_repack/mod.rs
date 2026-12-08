//! Sealed-page repacking on a real Directory World Home, driven through its
//! physical serving runtime: a repack vacates a sparse sealed generation
//! only once a checkpoint this runtime completed covers every page of it, a
//! pass completes at most one checkpoint for that and one after its steps so
//! reclaim can retire what it vacated, and every current value reads exactly
//! as published through repacks, a crash and recovery.
mod checkpoint_coverage;
mod covering_reuse;
mod crash_recovery;
mod racing_commits;
mod wal_first;

use super::wal_first_commits::{open, records};
use std::path::Path;
use worth_execution::ExecutionRequest;
use worth_query_testkit_application_oracle::facade::world_home::WorldHomeFixture;
use worth_store::physical_runtime::{
    AdmittedPhysicalRecordFormat, AdmittedRecordPlacementPolicy, AnchoredRecordName,
    AnchoredRecordPublication, ManifestEntryCapacity, PhysicalMutationDeadline,
    PhysicalRecordFormatDeclaration, PhysicalRecordPlacementPolicy, PhysicalSealedPageRepackPass,
    PhysicalSealedPageRepackPassEnd, ServingPhysicalRuntime,
};
use worth_store_application::StoreCommitDurability;
use worth_store_physical_format::PhysicalCheckpointSource;

const DURABILITY: StoreCommitDurability = StoreCommitDurability::StrictFullSync;
/// An inline value under the extent threshold of a 16 KiB page, large
/// enough that two of them never share a page.
const HALF_PAGE_VALUE: usize = 7_800;
/// Anchors whose first value stays current, so the generations it was
/// sealed in keep a live record a repack must relocate.
const KEPT: u8 = 3;
/// Anchors rewritten every round, releasing their previous value.
const CHURNED: u8 = 3;
const READ_LIMIT: u64 = 8 << 20;

/// Every anchor's current generation and bytes, in anchor order.
type Published = Vec<(AnchoredRecordName, u64, Vec<u8>)>;

fn open_home(location: &Path, bootstrap: bool) -> WorldHomeFixture {
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    open(location, DURABILITY, bootstrap, &execution)
}

fn placement() -> AdmittedRecordPlacementPolicy {
    let format = AdmittedPhysicalRecordFormat::admit(
        PhysicalRecordFormatDeclaration::builder().admit().unwrap(),
    );
    PhysicalRecordPlacementPolicy::builder()
        .manifest_capacity(ManifestEntryCapacity::new(64).unwrap())
        .admit(format)
        .unwrap()
}

fn anchor(kind: &str, index: u8) -> AnchoredRecordName {
    AnchoredRecordName::new(&format!("court.repack.{kind}-{index}")).unwrap()
}

/// Deterministic bytes distinct per `(seed, round)`.
fn value(seed: u8, round: u64) -> Vec<u8> {
    (0..HALF_PAGE_VALUE)
        .map(|index| seed ^ (round as u8).wrapping_mul(37) ^ (index as u8).rotate_left(3))
        .collect()
}

fn publish(serving: &ServingPhysicalRuntime, name: AnchoredRecordName, generation: u64, seed: u8) {
    serving
        .anchored_records()
        .expect("anchored record access")
        .publish(AnchoredRecordPublication::new(
            name,
            generation,
            value(seed, generation),
            placement(),
            PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
        ))
        .unwrap_or_else(|failure| panic!("{} publishes: {failure:?}", name.as_str()));
}

/// Seals sparse generations: the kept anchors' first values interleave with
/// churned values, and `rounds` more rounds release every churned value but
/// the last. Rounds `from..from + rounds` continue an earlier history.
fn seal_sparse_history(serving: &ServingPhysicalRuntime, from: u64, rounds: u64) {
    for round in from..from + rounds {
        for index in 0..KEPT.max(CHURNED) {
            if round == 0 && index < KEPT {
                publish(serving, anchor("kept", index), 0, index);
            }
            if index < CHURNED {
                publish(serving, anchor("churned", index), round, 100 + index);
            }
        }
    }
}

/// Every anchor's current value, read through the serving root.
fn current_values(serving: &ServingPhysicalRuntime) -> Published {
    let anchors = (0..KEPT)
        .map(|index| anchor("kept", index))
        .chain((0..CHURNED).map(|index| anchor("churned", index)));
    anchors
        .map(|name| {
            let record = serving
                .anchored_records()
                .expect("anchored record access")
                .read(name, READ_LIMIT)
                .unwrap_or_else(|failure| panic!("{} reads: {failure:?}", name.as_str()))
                .unwrap_or_else(|| panic!("{} has a current value", name.as_str()));
            (name, record.version().generation(), record.into_bytes())
        })
        .collect()
}

/// The values `seal_sparse_history` leaves current after `rounds` rounds. A
/// value published over generation `g` is current at `g + 1`.
fn expected_values(rounds: u64) -> Published {
    let last = rounds - 1;
    (0..KEPT)
        .map(|index| (anchor("kept", index), 1, value(index, 0)))
        .chain(
            (0..CHURNED).map(|index| (anchor("churned", index), rounds, value(100 + index, last))),
        )
        .collect()
}

/// How many records the serving root routes: a repack moves records and
/// never adds or drops one.
fn routed_records(serving: &ServingPhysicalRuntime) -> usize {
    records(serving).len()
}

/// One repack pass of at most `max_generations` under a request with no
/// ceiling; it may refuse.
fn repack_pass(
    serving: &ServingPhysicalRuntime,
    max_generations: u64,
) -> PhysicalSealedPageRepackPass {
    let cancellation = worth_execution::CancellationSource::new();
    let request = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(None),
        cancellation.token(),
        None,
    );
    serving
        .repack_sealed_pages_within_request(
            &ExecutionRequest::serial(&request),
            placement(),
            max_generations,
        )
        .unwrap_or_else(|(pass, stop)| panic!("repack stopped: {pass:?} {stop:?}"))
}

/// One repack pass that nothing races, so it does not refuse.
fn repack(serving: &ServingPhysicalRuntime, max_generations: u64) -> PhysicalSealedPageRepackPass {
    let pass = repack_pass(serving, max_generations);
    assert_ne!(
        pass.end,
        PhysicalSealedPageRepackPassEnd::Refused,
        "{pass:?}"
    );
    pass
}

/// Repacks until no sealed generation is sparse. Returns how many it vacated.
fn repack_until_idle(serving: &ServingPhysicalRuntime) -> u64 {
    let mut vacated = 0;
    loop {
        let pass = repack(serving, 64);
        vacated += pass.repacked_generations;
        if pass.end == PhysicalSealedPageRepackPassEnd::Idle {
            return vacated;
        }
    }
}

/// The sequence of the Home's selected checkpoint: it advances by one for
/// every checkpoint that completes and publishes.
fn checkpoint_sequence(location: &Path) -> u64 {
    let selected = std::fs::read(location.join("families").join("checkpoint.current"))
        .expect("the Home has a selected checkpoint");
    let payload = u32::from_le_bytes(selected[12..16].try_into().unwrap()) as usize;
    PhysicalCheckpointSource::decode_stream_header_record(&selected[..16 + payload + 4])
        .expect("the selected checkpoint opens with its header record")
        .identity()
        .sequence()
        .get()
}

/// One repack pass and how many checkpoints it completed.
fn counted_repack(
    serving: &ServingPhysicalRuntime,
    location: &Path,
    max_generations: u64,
) -> (PhysicalSealedPageRepackPass, u64) {
    let before = checkpoint_sequence(location);
    let pass = repack(serving, max_generations);
    (pass, checkpoint_sequence(location) - before)
}
