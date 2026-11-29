//! Owned refusal and last-owner custody for the new material receiver.
use crate::domain_computation::primary_graph::source_facts::SourceFactsAllocation;
use crate::ports::ManagedIndexCausePort;
use std::sync::Arc;
use worth_relational::facade::transactions::RelationalExecutionDenialCause as ExecutionCause;

pub mod causes;
pub use causes::{WorthQueryManagedIndexDenialCause, WorthQueryManagedIndexRefusal};

/// A failed managed-index operation with its exact owned cause and material custody.
pub struct WorthQueryManagedIndexDenial {
    cause: Box<dyn ManagedIndexCausePort>,
    // Owned diagnostic backing drops before the actual original grant.
    _allocation: Option<Arc<SourceFactsAllocation>>,
}

impl WorthQueryManagedIndexDenial {
    pub fn from_cause(
        cause: Box<dyn ManagedIndexCausePort>,
        allocation: Option<Arc<SourceFactsAllocation>>,
    ) -> Self {
        Self {
            cause,
            _allocation: allocation,
        }
    }

    /// Borrows the original typed cause; no session or root authority is exposed.
    pub fn cause(&self) -> WorthQueryManagedIndexDenialCause<'_> {
        self.cause.cause()
    }

    pub fn retain(
        mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Arc<Self>, ExecutionCause> {
        let allocation = match &self._allocation {
            Some(value) => Arc::clone(value),
            None => SourceFactsAllocation::open(execution)?,
        };
        allocation.claim_arc::<Self>(execution)?;
        self._allocation = Some(allocation);
        Ok(Arc::new(self))
    }
}

impl std::fmt::Debug for WorthQueryManagedIndexDenial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("ManagedIndexDenial")
            .field(&self.cause())
            .finish()
    }
}

impl PartialEq for WorthQueryManagedIndexDenial {
    fn eq(&self, other: &Self) -> bool {
        self.cause() == other.cause()
    }
}

impl Eq for WorthQueryManagedIndexDenial {}

worth_query_admission::query_denial_report!(WorthQueryManagedIndexDenial, denial => {
    use worth_query_admission::integration::denial_report::DenialDescription;
    use WorthQueryManagedIndexDenialCause as Cause;
    let cause: &dyn worth_execution::report::Reportable = match denial.cause() {
        Cause::CurrentControl(cause) => cause,
        Cause::Execution(cause) => cause,
        Cause::Request(cause) => return DenialDescription::forward(&cause),
        Cause::Interrupted(cause) => return DenialDescription::forward(&cause),
        Cause::GraphWork(cause) => cause,
        Cause::Product(cause) => cause,
        Cause::Principal(cause) => cause,
        Cause::Scope(cause) => cause,
        Cause::QueryAdmission(cause) => cause,
        Cause::QueryRead(cause) => cause,
        Cause::LiveAdmission(cause) => cause,
        Cause::Source(cause) => cause,
        Cause::Work(cause) => cause,
        Cause::Refused(cause) => return DenialDescription::forward(&cause),
        Cause::SourceVerification { authorization: Some(cause), .. } => return DenialDescription::forward(&cause),
        Cause::SourceVerification { execution: Some(cause), .. } => return DenialDescription::forward(&cause),
        Cause::SourceVerification { .. } | Cause::Installation(_) | Cause::NativeSource(_) | Cause::NativeAdmission(_) =>
            return worth_query_admission::query_denial_description!("query.managed_index.source", Unavailable, "The managed index source could not be admitted."),
    };
    DenialDescription::forward(cause)
}; denial => {
    use WorthQueryManagedIndexDenialCause as Cause;
    match denial.cause() {
        Cause::CurrentControl(cause) => Some(cause),
        Cause::Execution(cause) => Some(cause),
        Cause::GraphWork(cause) => Some(cause),
        Cause::Product(cause) => Some(cause),
        Cause::Principal(cause) => Some(cause),
        Cause::Scope(cause) => Some(cause),
        Cause::QueryAdmission(cause) => Some(cause),
        Cause::QueryRead(cause) => Some(cause),
        Cause::LiveAdmission(cause) => Some(cause),
        Cause::Source(cause) => Some(cause),
        Cause::Work(cause) => Some(cause),
        _ => None,
    }
});
