//! WORTH CAD point reads inside one oversized placement group: every face of
//! the 768-face group reads back exactly under a 128 KiB head working set
//! because a point read decodes only the head page row it names, while an
//! observation of the whole model still refuses with typed retryable
//! saturation and releases every borrow.
use super::super::{member_reads, open_profiled, read_entity};
use super::{build_high_degree_vertex, import_budget};
use worth_execution::report::{DenialClass, Disposition, Reportable, RetryHint};
use worth_execution::ExecutionRequest;
use worth_relational::facade::config::{RelationalRuntimeProfile, ResidencyBudget};
use worth_relational::facade::history::BranchId;
use worth_relational::facade::storage::RelationalStorageUnavailableCause;
use worth_relational::facade::transactions::RelationalExecutionDenialCause;

const POINT_READ_HEAD_BYTES: u64 = 128 * 1024;

fn point_read_budget() -> ResidencyBudget {
    ResidencyBudget {
        head_working_set_bytes: POINT_READ_HEAD_BYTES,
        historical_working_set_bytes: 128 * 1024,
        max_in_flight_fill_bytes: 128 * 1024,
        streaming_window_bytes: 32 * 1024,
    }
}

#[test]
fn cad_single_group_faces_read_back_by_slot_under_a_128_kib_head_budget() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("cad");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let main = BranchId("main".into());
    let profile = RelationalRuntimeProfile::AiWorkflow;
    let (faces, expected) = {
        let home = open_profiled(&location, import_budget(), profile, true, &execution);
        let runtime = home.home.relational().runtime();
        let (_, faces, _) = build_high_degree_vertex(runtime, &execution, &main);
        let probes = [faces[0], faces[383], faces[767]];
        let expected: Vec<_> = probes
            .iter()
            .map(|face| read_entity(runtime, &execution, &main, *face))
            .collect();
        assert!(
            expected.iter().all(Option::is_some),
            "the import reads every probe"
        );
        home.home.checkpoint(&execution).unwrap();
        crate::durable_run::world::close(home, &execution);
        (probes, expected)
    };

    let home = open_profiled(&location, point_read_budget(), profile, false, &execution);
    let runtime = home.home.relational().runtime();
    let mut costs = Vec::new();
    for (face, value) in faces.iter().zip(&expected) {
        let before = member_reads(&home);
        assert_eq!(
            &read_entity(runtime, &execution, &main, *face),
            value,
            "a cold face reads back exactly"
        );
        costs.push(member_reads(&home) - before);
        let pressure = runtime
            .inspect_what_happened()
            .residency_pressure()
            .unwrap();
        assert!(
            pressure.head_resident_bytes <= POINT_READ_HEAD_BYTES
                && pressure.head_borrowed_bytes == 0,
            "a point read never warms the 768-face group: {pressure:?}"
        );
    }
    assert!(
        costs.iter().all(|cost| *cost <= costs[0] + 1),
        "every face costs the same bounded member reads wherever it sits in the group: {costs:?}"
    );

    let (_, basis) = runtime
        .observe_branch(&runtime.main_branch_identity())
        .unwrap();
    let denial = runtime
        .read_truth()
        .read_observation(&execution, &basis.observation())
        .expect_err("observing the whole model must saturate the point-read budget");
    assert!(
        matches!(&denial, RelationalExecutionDenialCause::StorageUnavailable(unavailable)
            if unavailable.cause == RelationalStorageUnavailableCause::MemoryExhausted),
        "whole-group saturation is the typed transient MemoryExhausted cause, got {denial:?}"
    );
    assert_eq!(
        (denial.denial_class(), denial.disposition()),
        (
            DenialClass::Exhausted,
            Disposition::Retry(RetryHint::AfterBackoff)
        ),
    );
    drop(basis);
    let pressure = runtime
        .inspect_what_happened()
        .residency_pressure()
        .unwrap();
    assert_eq!(
        pressure.head_borrowed_bytes, 0,
        "refusal releases every borrow: {pressure:?}"
    );
    assert_eq!(
        &read_entity(runtime, &execution, &main, faces[1]),
        &expected[1],
        "after the refusal a point read still serves"
    );
    crate::durable_run::world::close(home, &execution);
}
