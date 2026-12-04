use super::WorthQueryApplicationObservedFact;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial as SelfDenial;

impl WorthQueryApplicationObservedFact {
    pub fn remains_equal_in(
        &self,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    ) -> Result<bool, worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial>
    {
        self.remains_equal_in_image(runtime, execution, snapshot, None)
    }
    pub fn remains_equal_in_image(
        &self,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
        applied: Option<
            &worth_relational::facade::runtime::RelationalPinnedRead<
                worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
            >,
        >,
    ) -> Result<bool, worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial>
    {
        let image = super::image::FactReadImage {
            runtime,
            before: snapshot,
            applied,
        };
        super::super::super::fact_verification_observation::value_comparison();
        let check_request = || {
            execution.consult().map_err(|stop| {
                SelfDenial::query_read_denial(
                    worth_relational::facade::runtime::QueryReadExecutionStop::Request(stop),
                    "decision fact comparison",
                )
            })
        };
        check_request()?;
        use super::source_currentness::Comparison;
        let equal = self
            .reobserve(&image, execution, Comparison::DecisionEquality)
            .map_err(|stop| {
                super::effect_support::comparison_stop(stop, "decision fact comparison")
            })?;
        check_request()?;
        Ok(equal)
    }
}

mod court_doors_for_test;
