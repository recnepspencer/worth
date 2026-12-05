//! Observations of a refused candidate and its independently captured checkpoints.

use super::rule::ReadSample;
use worth_query_execution::facade::domain_computation::WorthQueryApplicationCommitDenial;
use worth_relational::facade::durability::{
    CheckpointAllocatorInspection, CheckpointRecordIdentity, NativeRecordAllocationBytes,
    RelationalCheckpointInspection, RelationalCheckpointMember, RelationalNativeCheckpoint,
};
use worth_relational::facade::inspection::RecordReservationReport;
use worth_testkit_relational::cold_recovery::members_source;

pub struct Case {
    pub denial: WorthQueryApplicationCommitDenial,
    pub publication_unchanged: bool,
    pub before: RelationalNativeCheckpoint,
    pub after: RelationalNativeCheckpoint,
    pub reservations: RecordReservationReport,
    pub visits: Vec<u64>,
    pub reads: Vec<ReadSample>,
}

impl Case {
    pub fn assert_model_unchanged(&self) {
        let host = worth_query_testkit_execution_primary_graph_application_attempt_2::test_request_policy::serial_request();
        let execution = worth_execution::ExecutionRequest::serial(&host);
        assert!(
            self.reservations.records().len() > 0,
            "this refused commit really reserved ids"
        );
        assert!(self.publication_unchanged);
        let before = inspect(&execution, &self.before);
        let after = inspect(&execution, &self.after);
        assert_eq!(before.model, after.model);
        assert_eq!(
            model_members(&self.before, &before.record_allocation_bytes),
            model_members(&self.after, &after.record_allocation_bytes),
            "refusal must preserve every external model member byte"
        );
        assert!(
            after.symbol_identity_frontier >= before.symbol_identity_frontier,
            "abandoned symbol reservations are monotonic; published meanings remain exact"
        );
        assert_eq!(before.live_records, after.live_records);
        for image in [&before, &after] {
            assert_eq!(
                image
                    .record_allocation_bytes
                    .partition_high_water()
                    .unwrap(),
                image
                    .frontiers
                    .iter()
                    .map(|frontier| frontier.partition_id)
                    .max(),
                "the standalone capture derives its partition frontier from the decoded rows"
            );
        }
        CheckpointAllocatorInspection {
            frontiers: &before.frontiers,
            generations: &before.generations,
        }
        .verify_reported_advance(
            &CheckpointAllocatorInspection {
                frontiers: &after.frontiers,
                generations: &after.generations,
            },
            self.reservations
                .records()
                .map(CheckpointRecordIdentity::from),
        )
        .unwrap();
    }
}

fn inspect<'a>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    checkpoint: &'a RelationalNativeCheckpoint,
) -> RelationalCheckpointInspection<'a> {
    RelationalNativeCheckpoint::inspect_bytes_with_source(
        execution,
        checkpoint.bytes(),
        members_source(checkpoint),
    )
    .unwrap()
}

fn model_members<'a>(
    checkpoint: &'a RelationalNativeCheckpoint,
    allocator: &NativeRecordAllocationBytes<'_>,
) -> Vec<&'a RelationalCheckpointMember> {
    let mut allocation_members = std::collections::BTreeSet::new();
    allocator
        .visit_member_locators(|locator| {
            allocation_members.insert(locator);
        })
        .unwrap();
    checkpoint
        .members()
        .iter()
        .filter(|member| !allocation_members.contains(&member.locator()))
        .collect()
}
