//! Directory observations of an oversized publication under one writer.
//! Each chunk advances the physical record root once; the final root also
//! advances the journal anchor. The Relational court supplies the v14 corpus.

use sha2::{Digest, Sha256};
use std::{num::NonZeroU64, path::Path};
use worth_store::physical_runtime::certification::{
    BarrierTraceScope, MediaFaultDirective, MediaOperationRole, PhysicalBarrierEvent,
};
use worth_store::physical_runtime::{
    OrderedJournalBundleFailure, OrderedJournalPublication, OrderedJournalResolution,
    ServingPhysicalRuntime,
};
use worth_store_ordered_journal::facade::OrderedJournalName;
use worth_store_testkit_recovery_runtime::production_entry::{
    certified_release_serving::recovery_request,
    ordered_journals::canonical_journal_oracle::{
        deadline, open_with_faults, placement, prepared_store, serve_with_request,
    },
};

mod checkpoint_overlap;

const PAYLOAD_BYTES: usize = 42 << 20;
const CHUNK_BYTES: usize = 2 << 20;
const PRIOR: &[u8] = b"prior committed journal payload";

#[derive(Clone, Copy, Debug)]
struct FaultCut {
    seed: u64,
    ordinal: NonZeroU64,
    prefix: u64,
}

#[derive(Clone, Copy)]
struct ObservedRoot {
    generation: u64,
    journal_head: u64,
}

#[test]
fn seeded_chunk_faults_never_select_a_partial_directory_entry() {
    let output = std::env::var_os("WORTH_COMMIT_CHUNK_ITF_DIR").map(std::path::PathBuf::from);
    if let Some(output) = &output {
        std::fs::create_dir_all(output).unwrap();
    }
    let mut payload = vec![0x5a; PAYLOAD_BYTES];
    let write_attempts = run_publication(&payload, None, output.as_deref()).0;

    let mut prefixes = std::collections::BTreeSet::new();
    for seed in 0..256_u64 {
        // Most cuts exercise the first few chunks. Sample deeper prefixes
        // within the first half of the observed writes as a separate cohort.
        let span = if seed % 16 == 0 {
            write_attempts / 2
        } else {
            16
        };
        let mut schedule = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        schedule ^= schedule >> 13;
        let ordinal = if seed == 0 {
            NonZeroU64::MIN
        } else {
            NonZeroU64::new(1 + schedule % span).unwrap()
        };
        let prefix = 1 + (schedule >> 12) % 128;
        payload[..8].copy_from_slice(&seed.to_le_bytes());
        let (_, staged) = run_publication(
            &payload,
            Some(FaultCut {
                seed,
                ordinal,
                prefix,
            }),
            output.as_deref(),
        );
        if seed == 0 {
            assert_eq!(staged, 0, "the first write cuts the first chunk");
        }
        prefixes.insert(staged);
    }
    assert!(
        prefixes.len() > 2,
        "fault traces must span several observed append prefixes"
    );
}

fn run_publication(payload: &[u8], fault: Option<FaultCut>, output: Option<&Path>) -> (u64, u64) {
    let faults: Vec<_> = fault
        .map(|cut| {
            (
                MediaOperationRole::PositionedWrite,
                cut.ordinal,
                MediaFaultDirective::AllowPrefix { bytes: cut.prefix },
            )
        })
        .into_iter()
        .collect();
    let digest = Sha256::digest(payload).into();
    let store = prepared_store(&[PRIOR.to_vec()], 2);
    let (serving, activations) = open_with_faults(store.path(), &faults).unwrap();
    assert_eq!(
        serving.ordered_journal_batch_bytes() / 4,
        CHUNK_BYTES as u64
    );
    let before = observe(&serving);
    let reclaimed_before = serving
        .record_submission()
        .wal_observation()
        .unwrap()
        .reclaimed_segments();
    let write_attempts = serving.media_counters().positioned_write_attempts();
    if let Some(activation) = activations.first() {
        activation.arm().unwrap();
    }
    let barriers = output.map(|_| BarrierTraceScope::begin());
    let result = serving.publish_led(
        OrderedJournalName::relational_canonical_commits(),
        OrderedJournalPublication::new(2, payload.to_vec(), placement(), deadline()),
        (2, digest),
        None,
    );
    let checkpoints = barriers.map_or_else(Vec::new, |scope| {
        scope
            .drain_events()
            .into_iter()
            .filter_map(|event| match event {
                PhysicalBarrierEvent::CheckpointSealed {
                    root_generation,
                    covered_end_lsn,
                } => Some((root_generation, covered_end_lsn)),
                _ => None,
            })
            .collect::<Vec<_>>()
    });
    let write_attempts = serving.media_counters().positioned_write_attempts() - write_attempts;
    if let Some(activation) = activations.first() {
        assert!(
            activation.is_consumed(),
            "schedule {fault:?} missed its cut"
        );
        assert!(
            matches!(result, Err(OrderedJournalBundleFailure::ChunkWrite(_))),
            "schedule {fault:?} must cut staging: {result:?}"
        );
    } else {
        assert!(
            result.is_ok(),
            "oversized control must complete: {result:?}"
        );
    }

    let warm = if fault.is_some() {
        // The typed ChunkWrite refusal precedes submission of the journal
        // anchor. A torn write can put serving into inspection, where the
        // physical observation is still available but journal reads refuse.
        ObservedRoot {
            generation: root_generation(&serving),
            journal_head: before.journal_head,
        }
    } else {
        observe(&serving)
    };
    // Nothing else writes in this fixture. Subtract the independently observed
    // anchor advance so the physical generation delta counts only chunk receipts.
    let staged = (warm.generation - before.generation) - (warm.journal_head - before.journal_head);
    let required = payload.len().div_ceil(CHUNK_BYTES) as u64;
    let expected_head = if fault.is_some() {
        before.journal_head
    } else {
        before.journal_head + 1
    };
    if fault.is_some() {
        assert!(
            staged < required,
            "a staging fault interrupts a proper prefix"
        );
    } else {
        assert_eq!(warm.journal_head, expected_head);
        assert_eq!(staged, required, "each chunk selected one physical root");
        let reclaimed = serving
            .record_submission()
            .wal_observation()
            .unwrap()
            .reclaimed_segments();
        assert!(
            reclaimed > reclaimed_before,
            "chunk staging recycled a WAL window"
        );
    }
    let _ = serving.abort();
    let recovered = serve_with_request(
        store.path(),
        "after terminating the oversized journal publication",
        large_payload_recovery(store.path()),
    );
    let journal = recovered.canonical_commits().unwrap();
    let cold = observe(&recovered);
    assert_eq!(cold.journal_head, expected_head, "{fault:?}");
    assert!(
        cold.generation >= warm.generation,
        "{fault:?} lost a selected physical root"
    );
    assert_eq!(
        journal.read(before.journal_head, 4096).unwrap().bytes(),
        PRIOR
    );
    let resolution = journal.resolve(2, digest).unwrap();
    if fault.is_some() {
        assert_eq!(
            resolution,
            OrderedJournalResolution::NotCommitted {
                head: before.journal_head
            }
        );
    } else {
        assert!(matches!(resolution, OrderedJournalResolution::Committed(_)));
        assert!(journal.read(2, payload.len() as u64).unwrap().bytes() == payload);
    }
    if let Some(output) = output {
        if fault.is_none() {
            assert!(
                checkpoints.iter().any(
                    |(root, _)| before.generation < *root && *root < before.generation + staged
                ),
                "a real checkpoint covered a proper durable chunk prefix"
            );
        }
        write_trace(output, fault, before, warm, cold, staged, &checkpoints);
    }
    let _ = recovered.close();
    (write_attempts, staged)
}

fn large_payload_recovery(path: &Path) -> recovery_request::PhysicalRecoveryOpenRequest {
    use recovery_request::*;
    let mut limits = declaration(256 << 20, 4096);
    // Recovery independently observes the retained WAL and selected pages
    // and extents. For a 42 MiB body these observations exceed 64 MiB.
    limits.observation_bytes = 4 * ADMITTED_BYTES;
    let configuration = PhysicalRecoveryStaticConfiguration::current()
        .with_durability_declaration(serving_durability(NonZeroU64::new(16 << 20).unwrap()));
    open(path, limits, configuration)
}

fn root_generation(serving: &ServingPhysicalRuntime) -> u64 {
    serving
        .observer()
        .acquisition_snapshot()
        .unwrap()
        .root_generation()
}

/// Physical root generation and journal head observed independently.
fn observe(serving: &ServingPhysicalRuntime) -> ObservedRoot {
    let head = serving
        .canonical_commits()
        .unwrap()
        .head()
        .unwrap()
        .unwrap()
        .position();
    ObservedRoot {
        generation: root_generation(serving),
        journal_head: head,
    }
}

fn write_trace(
    output: &Path,
    fault: Option<FaultCut>,
    before: ObservedRoot,
    warm: ObservedRoot,
    cold: ObservedRoot,
    staged: u64,
    checkpoint_sources: &[(u64, u64)],
) {
    use serde_json::json;
    let state = |chunks: u64, covered: u64, head: u64, reopened: bool| {
        json!({
            "earlyManifest": false,
            "earlyCheckpoint": false,
            "state": {
                "durableChunks": {"#bigint": chunks.to_string()},
                "coveredChunks": {"#bigint": covered.to_string()},
                "walChunks": {"#bigint": (chunks - covered).to_string()},
                "head": {"#bigint": head.to_string()},
                "reopened": reopened,
            }
        })
    };
    let mut covered = 0;
    let mut states = vec![state(0, covered, before.journal_head, false)];
    let mut checkpoints = checkpoint_sources.iter().peekable();
    for chunks in 1..=staged {
        states.push(state(chunks, covered, before.journal_head, false));
        while checkpoints
            .next_if(|(root, lsn)| {
                assert!(*lsn > 0, "sealed checkpoint reports a WAL cutoff");
                *root == before.generation + chunks
            })
            .is_some()
        {
            assert!(
                chunks > covered,
                "checkpoint covers additional durable redo"
            );
            covered = chunks;
            states.push(state(chunks, covered, before.journal_head, false));
        }
    }
    assert!(
        checkpoints.peek().is_none(),
        "checkpoint source was outside the durable prefix"
    );
    if warm.journal_head != before.journal_head {
        states.push(state(staged, covered, warm.journal_head, false));
    }
    states.push(state(staged, covered, cold.journal_head, true));
    let (name, schedule) = fault.map_or_else(
        || ("directory_complete.itf.json".to_owned(), json!(null)),
        |cut| {
            (
                format!("directory_{:03}.itf.json", cut.seed),
                json!({ "seed": cut.seed, "cut": cut.ordinal.get(), "prefix": cut.prefix }),
            )
        },
    );
    let trace = json!({
        "#meta": {
            "schedule": schedule,
            "physicalRoots": [before.generation, warm.generation, cold.generation],
            "physicalCheckpointSources": checkpoint_sources,
        },
        "vars": ["earlyManifest", "earlyCheckpoint", "state"],
        "states": states
    });
    std::fs::write(output.join(name), serde_json::to_vec(&trace).unwrap()).unwrap();
}
