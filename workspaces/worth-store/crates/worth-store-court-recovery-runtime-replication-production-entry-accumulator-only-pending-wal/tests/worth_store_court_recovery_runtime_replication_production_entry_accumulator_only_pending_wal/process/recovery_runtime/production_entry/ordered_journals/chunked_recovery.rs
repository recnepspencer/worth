//! Seeded Directory faults on one oversized journal publication. The
//! Relational Home court separately verifies the actual v14 commit payload.

use sha2::{Digest, Sha256};
use std::num::NonZeroU64;
use worth_store::physical_runtime::certification::{
    MediaFaultDirective, MediaOperationRole,
};
use worth_store::physical_runtime::{
    OrderedJournalBundleFailure, OrderedJournalName, OrderedJournalPublication,
    OrderedJournalResolution,
};
use worth_store_testkit_recovery_runtime::production_entry::ordered_journals::canonical_journal_oracle::{
    deadline, open_with_faults, placement, prepared_store, serve_with_request,
};

use worth_store_testkit_recovery_runtime::production_entry::certified_release_serving::recovery_request;

const PAYLOAD_BYTES: usize = 42 << 20;
const PRIOR: &[u8] = b"prior committed journal payload";

#[test]
fn seeded_chunk_faults_never_select_a_partial_directory_entry() {
    let output = std::env::var_os("WORTH_COMMIT_CHUNK_ITF_DIR").map(std::path::PathBuf::from);
    if let Some(output) = &output {
        std::fs::create_dir_all(output).unwrap();
    }
    let mut payload = vec![0x5a; PAYLOAD_BYTES];
    for seed in 0..256_u64 {
        // Independently vary the cut ordinal and how far its write reaches.
        let mut schedule = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        schedule ^= schedule >> 13;
        let ordinal = NonZeroU64::new(1 + schedule % 16).unwrap();
        let prefix = 1 + (schedule >> 12) % 128;
        payload[..8].copy_from_slice(&seed.to_le_bytes());
        let digest = Sha256::digest(&payload).into();
        let store = prepared_store(&[PRIOR.to_vec()], 2);
        let (serving, activations) = open_with_faults(
            store.path(),
            &[(
                MediaOperationRole::PositionedWrite,
                ordinal,
                MediaFaultDirective::AllowPrefix { bytes: prefix },
            )],
        )
        .expect("positioned writes admit torn-prefix faults");
        activations[0].arm().unwrap();
        let result = serving.publish_led(
            OrderedJournalName::relational_canonical_commits(),
            OrderedJournalPublication::new(2, payload.clone(), placement(), deadline()),
            (2, digest),
            None,
        );
        assert!(activations[0].is_consumed(), "seed {seed} missed its cut");
        assert!(
            matches!(result, Err(OrderedJournalBundleFailure::ChunkWrite(_))),
            "seed {seed} cut must precede the journal manifest: {result:?}"
        );
        let _ = serving.abort();
        let recovered = serve_with_request(
            store.path(),
            "after the torn provisional record",
            recovery_request::request_with_memory(store.path(), 128 << 20),
        );
        let journal = recovered.canonical_commits().unwrap();
        let head = journal.head().unwrap().unwrap().position();
        assert_eq!(
            head, 1,
            "seed {seed}: provisional record became a journal entry"
        );
        assert_eq!(journal.read(1, 4096).unwrap().bytes(), PRIOR);
        assert_eq!(
            journal.resolve(2, digest).unwrap(),
            OrderedJournalResolution::NotCommitted { head: 1 }
        );
        if let Some(output) = &output {
            let initial = serde_json::json!({
                "earlyManifest": false,
                "state": { "durableChunks": {"#bigint":"0"}, "selectedChunks": {"#bigint":"1"}, "manifestSelected": false }
            });
            let observed = serde_json::json!({
                "earlyManifest": false,
                "state": { "durableChunks": {"#bigint":"0"}, "selectedChunks": {"#bigint":head.to_string()}, "manifestSelected": head > 1 }
            });
            let trace = serde_json::json!({
                "#meta": {"seed": seed, "cut": ordinal.get(), "prefix": prefix},
                "vars": ["earlyManifest", "state"],
                "states": [initial, observed]
            });
            std::fs::write(
                output.join(format!("directory_{seed:03}.itf.json")),
                serde_json::to_vec(&trace).unwrap(),
            )
            .unwrap();
        }
        let _ = recovered.close();
    }
}
