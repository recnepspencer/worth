//! Group replacement history follows the retained publication and reader roots.
use worth_execution::ExecutionRequest;
use worth_relational::facade::durability::{
    RecoveryVerificationMode, RelationalDurableCheckpointSource, RelationalDurableRecoverySource,
    RelationalNativeCheckpoint,
};
use worth_relational::facade::transactions::{EntityReference, WorkerIntentBatch};
use worth_testkit_relational::cold_recovery::immutable_source;
use worth_testkit_relational::durable_medium::TestDurableMedium;
use worth_testkit_relational::initial_input_source::capture;
use worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request;

use super::fixture::{commit, connect, read, relation, scope, start};
use super::schema::{self, COUPLING};
use super::{disconnect, durable_runtime_with, snapshot_for_owner_branch};
use crate::relational::relational_certification::cold_residency::selected_directory::NamingDirectory;

fn group_bytes(checkpoint: &RelationalNativeCheckpoint) -> u64 {
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Wire {
        manifest: Manifest,
    }
    #[derive(Deserialize)]
    struct Manifest {
        naming: NamingDirectory,
    }
    let frame = checkpoint
        .bytes()
        .strip_prefix(b"WORTH-REL-CHK28\n")
        .unwrap();
    let wire: Wire = rmp_serde::from_slice(frame).unwrap();
    wire.manifest
        .naming
        .branches
        .iter()
        .flat_map(|root| &root.pages)
        // Native naming pages keep the group tables in their own domains.
        .filter(|page| matches!(page.first.first(), Some(0 | 11..=13)))
        .map(|page| page.member.length)
        .sum()
}

#[test]
fn group_replacements_leave_the_selected_checkpoint_without_changing_a_pinned_read() {
    let host = serial_request();
    let request = &ExecutionRequest::serial(&host);
    let medium = TestDurableMedium::new();
    let runtime = durable_runtime_with(&medium, u64::MAX / 4, schema::registry(true, true));
    let main = runtime.main_branch_identity().branch_id().clone();
    let born = start(request, &runtime, true, true);
    let pin = runtime
        .read_truth()
        .pin_read_capability(&born.commit.snapshot, &[], request)
        .unwrap();
    let historical = pin
        .read_projected_aggregate(request, scope(born.face, 1))
        .unwrap();
    let baseline = group_bytes(capture(&runtime, request).checkpoint());

    let mut coupling = born.coupling;
    let mut first_replacement = None;
    let mut intermediate_snapshots = Vec::new();
    for _ in 0..40 {
        let split = commit(request, &runtime, disconnect(coupling), Vec::new());
        first_replacement.get_or_insert(split.commit.commit_id);
        assert_ne!(
            read(request, &runtime, &split.snapshot, born.face, 1).identity(),
            historical.identity()
        );
        let join = relation(
            COUPLING,
            "reconnect",
            EntityReference::Existing(born.face),
            EntityReference::Existing(born.vertex),
        );
        let merged = commit(
            request,
            &runtime,
            WorkerIntentBatch::new("join").push(connect(&join)),
            Vec::new(),
        );
        coupling = merged.created_relation(&join).unwrap();
        intermediate_snapshots.extend([split.snapshot.clone(), merged.snapshot.clone()]);
    }
    let final_split = commit(request, &runtime, disconnect(coupling), Vec::new());
    let written = born.commit.commit.commit_id;
    let expected_current = read(request, &runtime, &final_split.snapshot, born.face, 1).identity();
    let expanded = group_bytes(capture(&runtime, request).checkpoint());
    assert!(
        expanded > 4 * baseline,
        "the fixture must produce a replacement history"
    );
    for snapshot in intermediate_snapshots {
        runtime.snapshots().release_snapshot(&snapshot).unwrap();
    }
    while runtime.run_branch_root_reclamation_pass().roots_reclaimed() != 0 {}
    let selectively_retained = group_bytes(capture(&runtime, request).checkpoint());
    assert!(
        selectively_retained <= 3 * baseline,
        "{baseline} baseline, {expanded} with history, {selectively_retained} selected while pinned"
    );
    let still_pinned = pin
        .read_projected_aggregate(request, scope(born.face, 1))
        .unwrap();
    assert_eq!(still_pinned.identity(), historical.identity());
    assert_eq!(
        still_pinned.members().collect::<Vec<_>>(),
        historical.members().collect::<Vec<_>>()
    );
    drop(pin);
    runtime
        .snapshots()
        .release_snapshot(&born.commit.snapshot)
        .unwrap();
    runtime.run_branch_root_reclamation_pass();
    let compacted = capture(&runtime, request);
    let unpinned = group_bytes(compacted.checkpoint());
    assert!(
        unpinned < selectively_retained,
        "{selectively_retained} bytes while pinned, {unpinned} after release"
    );

    let checkpoint = compacted.checkpoint();
    let source = immutable_source(checkpoint, &medium);
    let selected = RelationalDurableCheckpointSource::new(
        checkpoint.covered_position().unwrap(),
        checkpoint.covered_branch_transitions().unwrap(),
        checkpoint.clone(),
    );
    let source =
        RelationalDurableRecoverySource::new(Some(selected), Vec::new(), Vec::new(), source);
    let mut cold = durable_runtime_with(&medium, u64::MAX / 4, schema::registry(true, true));
    let recovery = cold
        .durability()
        .recovery_plan_from_source(
            request,
            source,
            RecoveryVerificationMode::NormalRecoveryVerification,
        )
        .unwrap();
    cold.durability_recovery()
        .recover(request, recovery)
        .unwrap();
    let selected = snapshot_for_owner_branch(&cold, &main);
    let current = read(request, &cold, &selected, born.face, 1);
    assert_eq!(current.identity(), expected_current);
    assert_ne!(current.identity(), historical.identity());
    assert_eq!(current.len(), 1);

    if let Some(path) = std::env::var_os("WORTH_GROUP_REPLACEMENT_ITF") {
        let states = serde_json::json!([
            {},
            {
                "written": written.0,
                "replacement": first_replacement.unwrap().0,
                "basis": written.0,
                "pinned": true,
                "kept": selectively_retained > unpinned,
                "visible": still_pinned.identity() == historical.identity(),
            },
            {
                "written": written.0,
                "replacement": first_replacement.unwrap().0,
                "basis": final_split.commit.commit_id.0,
                "pinned": false,
                "kept": unpinned >= selectively_retained,
                "visible": current.identity() == historical.identity(),
            }
        ]);
        std::fs::write(path, serde_json::json!({ "states": states }).to_string()).unwrap();
    }
}
