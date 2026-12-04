//! Original native owner stops from a non-driving output observation.
use crate::domain_computation::primary_graph::application_query::SourceQueryObservationStop;
use crate::domain_computation::primary_graph::{
    WorthQueryCurrentOutputDenial, WorthQueryInvariantDecisionPlanDenial,
    WorthQueryOutputDemandDenial,
};
use worth_query_execution_contracts::facade::ConsumedOutputVerificationStop;
use worth_query_execution_contracts::facade::SettlementRegistrationStop;
/// Original admission, source-read or output-verification refusal.
/// The causal accessors retain native failure meaning; a refusal grants no
/// pending state or independent source/currentness authority.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryOutputAvailabilityDenial {
    cause: Box<Cause>,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Cause {
    ContextUnavailable,
    SourceMismatch,
    Decision(WorthQueryInvariantDecisionPlanDenial),
    SourceQuery(SourceQueryObservationStop),
    Producer(WorthQueryOutputDemandDenial),
    Verification(ConsumedOutputVerificationStop),
    Registration(SettlementRegistrationStop),
    Current(WorthQueryCurrentOutputDenial),
}
impl From<Cause> for WorthQueryOutputAvailabilityDenial {
    fn from(cause: Cause) -> Self {
        Self {
            cause: Box::new(cause),
        }
    }
}
impl std::fmt::Display for WorthQueryOutputAvailabilityDenial {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "output availability: {:?}", self.cause)
    }
}
impl std::error::Error for WorthQueryOutputAvailabilityDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self.cause.as_ref() {
            Cause::Decision(cause) => Some(cause),
            Cause::SourceQuery(cause) => Some(cause),
            Cause::Producer(cause) => Some(cause),
            Cause::Verification(cause) => Some(cause),
            Cause::Current(cause) => Some(cause),
            Cause::ContextUnavailable | Cause::SourceMismatch | Cause::Registration(_) => None,
        }
    }
}

impl WorthQueryOutputAvailabilityDenial {
    pub fn source_query_stop(stop: SourceQueryObservationStop) -> Self {
        Cause::SourceQuery(stop).into()
    }
    /// The original source Query admission refusal, if that phase stopped.
    pub fn query_admission_denial(
        &self,
    ) -> Option<&crate::domain_computation::primary_graph::WorthQueryApplicationQueryAdmissionDenial>
    {
        match self.cause.as_ref() {
            Cause::SourceQuery(SourceQueryObservationStop::Admission(stop))
            | Cause::SourceQuery(SourceQueryObservationStop::Preparation { cause: stop, .. }) => {
                Some(stop)
            }
            _ => None,
        }
    }
    /// The original admitted Query read refusal, if that phase stopped.
    pub fn query_execution_denial(
        &self,
    ) -> Option<&crate::domain_computation::primary_graph::WorthQueryApplicationOneShotDenial> {
        match self.cause.as_ref() { Cause::SourceQuery(SourceQueryObservationStop::Read(crate::domain_computation::primary_graph::application_query::WorthQueryAdmittedOneShotStop::Execution(stop))) => Some(stop), _ => None }
    }
    /// Exact owned managed Source read failure, including domain/request causes.
    pub fn managed_source_query_denial(&self) -> Option<&crate::domain_computation::primary_graph::application_query::managed_index::WorthQueryManagedIndexDenial>{
        match self.cause.as_ref() {
            Cause::SourceQuery(SourceQueryObservationStop::ManagedIndex(cause)) => {
                Some(cause.as_ref())
            }
            _ => None,
        }
    }
    pub fn current_output_denial(&self) -> Option<&WorthQueryCurrentOutputDenial> {
        match self.cause.as_ref() {
            Cause::Current(stop) => Some(stop),
            _ => None,
        }
    }
}

pub mod demand_stop;

impl worth_execution::ChargedBytes for WorthQueryOutputAvailabilityDenial {
    fn additional_charged_bytes(&self) -> u64 {
        use SourceQueryObservationStop as Query;
        let payload=match self.cause.as_ref(){
 Cause::Decision(stop)=>stop.additional_charged_bytes(),
 Cause::Producer(stop)=>stop.additional_charged_bytes(),
 Cause::Current(stop)=>stop.additional_charged_bytes(),
 Cause::SourceQuery(Query::Principal(stop))=>stop.additional_charged_bytes(),
 Cause::SourceQuery(Query::Scope(stop))=>stop.additional_charged_bytes(),
 Cause::SourceQuery(Query::Admission(stop)) | Cause::SourceQuery(Query::Preparation { cause: stop, .. })=>stop.additional_charged_bytes(),
 Cause::SourceQuery(Query::SourceFacts(stop))=>stop.additional_charged_bytes(),
 Cause::SourceQuery(Query::CurrentControl(stop))=>stop.additional_charged_bytes(),
 Cause::SourceQuery(Query::Read(crate::domain_computation::primary_graph::application_query::WorthQueryAdmittedOneShotStop::Execution(stop)))=>stop.additional_charged_bytes(),
 // Installation diagnostics remain owned by Installation, which does not yet
 // expose a resident-error quote. They refuse retained error storage.
 Cause::SourceQuery(Query::Installation(_))=>u64::MAX,
 // Shared error backing and Arc were paid by the original managed read.
 Cause::SourceQuery(Query::ManagedIndex(_))=>0,
 Cause::ContextUnavailable|Cause::SourceMismatch|Cause::Verification(_)|Cause::Registration(_)|Cause::SourceQuery(_)=>0,
 };
        (std::mem::size_of::<Cause>() as u64).saturating_add(payload)
    }
}
