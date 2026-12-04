use crate::dispatch_unresolved_cause::QueryDispatchUnresolvedCause;
use worth_foundational::facade::ExternalEffectNoEffectCause;

/// The one durable observation of an attempt's external contact.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QueryDispatchRecordedObservation {
    Completed,
    Acknowledged,
    ProvenNoEffect(ExternalEffectNoEffectCause),
    Unresolved(QueryDispatchUnresolvedCause),
}
