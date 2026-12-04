use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use crate::domain_computation::provider_session::WorthQueryManagedGraphWorkSession;
use crate::domain_computation::runtime_time::WorthQueryRuntimeTimeDenial;
use worth_foundational::facade::CanonicalTimestamp;
use worth_query_execution_layout::facade::schema_layout::WorthQueryPrimaryGraphLayout;
use worth_relational::facade::history::BranchId;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// The reading of the clock the operation's environment keeps, if any.
    /// No credential is ever judged at it.
    pub(in crate::domain_computation::authorization::operation_admission) fn environment_time(
        &self,
        work: &WorthQueryManagedGraphWorkSession<WorthQueryPrimaryGraphLayout>,
    ) -> Option<CanonicalTimestamp> {
        self.environment_time_of(work.branch().relational())
    }

    /// The trusted instant a branch settlement onto `branch` is admitted at:
    /// its environment's clock reading where it keeps one, else one reading
    /// of the Home's installed runtime time source, exactly as an operation
    /// authored on that branch is. A source that cannot be read refuses; no
    /// other clock stands in.
    pub fn settlement_admitted_at(
        &self,
        branch: &BranchId,
    ) -> Result<CanonicalTimestamp, WorthQueryRuntimeTimeDenial> {
        self.environment_time_of(branch)
            .map_or_else(|| self.authorization_clock.admission_timestamp(), Ok)
    }

    pub(super) fn environment_time_of(&self, branch: &BranchId) -> Option<CanonicalTimestamp> {
        let unix_nanos = self
            .product_runtime
            .environment_clock_of_relational(&branch.0)?;
        Some(CanonicalTimestamp {
            // Dividing a u64 nanosecond coordinate by 1,000 always fits i64.
            micros_since_unix_epoch: (unix_nanos / 1_000) as i64,
        })
    }
}
