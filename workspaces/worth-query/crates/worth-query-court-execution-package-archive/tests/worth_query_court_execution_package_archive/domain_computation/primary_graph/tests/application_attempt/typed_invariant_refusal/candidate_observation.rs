//! Observations of a refused candidate and its independently captured checkpoints.

use super::rule::ReadSample;
use worth_query_execution::facade::domain_computation::WorthQueryApplicationCommitDenial;
use worth_relational::facade::durability::{
    CheckpointAllocatorInspection, CheckpointRecordIdentity, RelationalNativeCheckpoint,
};
use worth_relational::facade::inspection::RecordReservationReport;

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
        assert_eq!(
            self.before.members(),
            self.after.members(),
            "refused commit must leave every external checkpoint member unchanged"
        );
        let before =
            RelationalNativeCheckpoint::inspect_bytes(&execution, self.before.bytes()).unwrap();
        let after =
            RelationalNativeCheckpoint::inspect_bytes(&execution, self.after.bytes()).unwrap();
        assert_eq!(before.model, after.model);
        assert!(
            after.symbol_identity_frontier >= before.symbol_identity_frontier,
            "abandoned symbol reservations are monotonic; published meanings remain exact"
        );
        assert_eq!(before.live_records, after.live_records);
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
