//! The time a fork's operations are admitted at.
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use crate::domain_computation::provider_session::WorthQueryManagedGraphWorkSession;
use worth_foundational::facade::CanonicalTimestamp;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// The reading of the clock the operation's environment keeps, if any.
    /// No credential is ever judged at it.
    pub(super) fn environment_time(
        &self,
        work: &WorthQueryManagedGraphWorkSession,
    ) -> Option<CanonicalTimestamp> {
        let branch = work.branch().relational();
        let unix_nanos = self
            .runtime
            .product_runtime
            .environment_clock_of_relational(&branch.0)?;
        Some(CanonicalTimestamp {
            micros_since_unix_epoch: i64::try_from(unix_nanos / 1_000).ok()?,
        })
    }
}
