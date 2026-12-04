//! Installed application outputs state.
use super::*;

pub struct ApplicationOutputState {
    pub output_producer_routes:
        super::super::application_contribution::WorthQueryInstalledOutputProducerRoutes,
    pub output_readiness_routes:
        super::super::application_contribution::WorthQueryInstalledOutputReadinessRoutes,
    pub next_output_producer_attempt: AtomicU64,
    pub output_demands: super::super::application_output_demand::WorthQueryOutputDemandRegistry,
    pub recovered_outputs: super::super::application_output_demand::WorthQueryRecoveredOutputs,
}
