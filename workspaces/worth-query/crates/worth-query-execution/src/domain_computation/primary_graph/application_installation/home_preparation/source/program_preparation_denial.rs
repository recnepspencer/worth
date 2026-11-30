//! The original owner cause remains typed across programme preparation refusal.
#[derive(Debug)]
pub enum QueryHomeSignalProgramPreparationDenial {
    Source(super::WorthQueryPrimaryGraphInstallationDenial),
    Producer(super::WorthQueryPrimaryGraphInstallationDenial),
    PrimaryGraph(super::WorthQueryPrimaryGraphInstallationDenial),
    Conditional(Box<crate::domain_computation::primary_graph::conditional_operation::WorthQueryConditionalRuntimeInstallationDenial>),
    Bridge(Box<worth_runtime_bridge::facade::BridgeConditionalDenial>),
    Authored(Box<worth_runtime_bridge::facade::BridgeAuthoredReadmissionDenial>),
}

worth_query_admission::query_denial_report!(
    QueryHomeSignalProgramPreparationDenial, "query.home.signal_program_preparation",
    "The Home's Signal programme could not be prepared.",
    match {
        Self::Source(cause) | Self::Producer(cause) | Self::PrimaryGraph(cause) => (from cause),
        Self::Conditional(cause) => (from cause.as_ref()),
        Self::Bridge(_) | Self::Authored(_) => (Unavailable),
    }
);
