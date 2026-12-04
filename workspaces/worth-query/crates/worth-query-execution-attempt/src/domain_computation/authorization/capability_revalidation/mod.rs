pub use super::WorthQueryRetainedCapabilityAuthorization;
pub mod denial;
pub mod observation;
pub use observation::WorthQueryCapabilityRevalidationObservation;

pub struct WorthQueryCapabilityRefresh<'refresh> {
    pub session: crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity,
    pub product: &'refresh crate::basis::WorthQueryProductObservationLease,
    pub installed: &'refresh super::capability_registry::WorthQueryInstalledCapabilityPlan,
    pub sample: super::WorthQueryRuntimeTimeSample,
}
