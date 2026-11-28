use crate::canonical_digest::canonical_digest;

use std::sync::Arc;

use crate::identity::{AsyncInFlightRequestIdentityTag, AsyncRequestIdentityTag, BridgeIdentity};
use worth_signal::facade::{
    AdmittedResourceRequest, InFlightResourceRequest, ResourceAttemptId, ResourceRequestHandle,
};

use super::super::LoweredBridgeAsyncSourceDeclaration;
use super::binding::ValidatedBridgeAsyncRequestBasisBinding;
use super::counters::BridgeAsyncRequestIdentityCounters;

pub type BridgeAsyncRequestIdentity = BridgeIdentity<AsyncRequestIdentityTag>;
pub(super) type BridgeAsyncInFlightRequestIdentityHandle =
    BridgeIdentity<AsyncInFlightRequestIdentityTag>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BridgeAsyncRequestRuntimeIdentity {
    key: u64,
}

impl BridgeAsyncRequestRuntimeIdentity {
    pub(crate) fn new(key: u64) -> Self {
        Self { key }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeAsyncRequestAdmissionRequest {
    lowered: LoweredBridgeAsyncSourceDeclaration,
    basis_binding: ValidatedBridgeAsyncRequestBasisBinding,
}

impl BridgeAsyncRequestAdmissionRequest {
    pub(super) fn new(
        lowered: LoweredBridgeAsyncSourceDeclaration,
        basis_binding: ValidatedBridgeAsyncRequestBasisBinding,
    ) -> Self {
        Self {
            lowered,
            basis_binding,
        }
    }

    pub fn lowered(&self) -> &LoweredBridgeAsyncSourceDeclaration {
        &self.lowered
    }

    pub fn basis_binding(&self) -> &ValidatedBridgeAsyncRequestBasisBinding {
        &self.basis_binding
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeAsyncInFlightRequestIdentity {
    in_flight_identity: BridgeAsyncInFlightRequestIdentityHandle,
    request_identity: BridgeAsyncRequestIdentity,
    in_flight: InFlightResourceRequest,
    counters: BridgeAsyncRequestIdentityCounters,
    canonical_basis: Arc<str>,
    digest: Arc<str>,
}

impl BridgeAsyncInFlightRequestIdentity {
    pub(super) fn new(
        request_identity: &BridgeAsyncRequestIdentity,
        in_flight: InFlightResourceRequest,
        counters: BridgeAsyncRequestIdentityCounters,
    ) -> Self {
        let canonical_basis = Arc::<str>::from(format!(
            "bridge-async-in-flight-request|request={}|handle={}#{}|attempt={}|status={:?}|intent={}",
            request_identity.as_str(),
            in_flight.handle().request_id().get(),
            in_flight.handle().generation().get(),
            in_flight.attempt().get(),
            in_flight.status(),
            in_flight.request_intent_digest().as_str(),
        ));
        let digest = canonical_digest(&canonical_basis);
        Self {
            in_flight_identity: BridgeAsyncInFlightRequestIdentityHandle::admit_bridge_owned(
                digest.for_domain("bridge-async-in-flight-request-id"),
            ),
            request_identity: request_identity.clone(),
            in_flight,
            counters,
            canonical_basis,
            digest: Arc::from(digest.for_domain("bridge-async-in-flight-request")),
        }
    }

    pub fn in_flight_identity(&self) -> &BridgeAsyncInFlightRequestIdentityHandle {
        &self.in_flight_identity
    }

    pub fn request_identity(&self) -> &BridgeAsyncRequestIdentity {
        &self.request_identity
    }

    pub fn in_flight(&self) -> &InFlightResourceRequest {
        &self.in_flight
    }

    pub fn counters(&self) -> &BridgeAsyncRequestIdentityCounters {
        &self.counters
    }

    pub fn canonical_basis(&self) -> &str {
        self.canonical_basis.as_ref()
    }

    pub fn digest(&self) -> &str {
        self.digest.as_ref()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdmittedBridgeAsyncRequestIdentity {
    bridge_runtime_key: u64,
    // External Signal-owner admission has external custody; Bridge-owned
    // requests retain their local runtime through finalization and retries.
    runtime_custody: Option<crate::signal_runtime::BridgeSignalRuntimeCustody>,
    request_identity: BridgeAsyncRequestIdentity,
    lowered: LoweredBridgeAsyncSourceDeclaration,
    basis_binding: ValidatedBridgeAsyncRequestBasisBinding,
    signal_admission: AdmittedResourceRequest,
    request_intent_digest: Arc<str>,
    in_flight_identity: BridgeAsyncInFlightRequestIdentity,
    counters: BridgeAsyncRequestIdentityCounters,
    canonical_basis: Arc<str>,
    digest: Arc<str>,
}

impl AdmittedBridgeAsyncRequestIdentity {
    pub(super) fn new(
        bridge_runtime_key: u64,
        request_identity: BridgeAsyncRequestIdentity,
        lowered: LoweredBridgeAsyncSourceDeclaration,
        basis_binding: ValidatedBridgeAsyncRequestBasisBinding,
        signal_admission: AdmittedResourceRequest,
        request_intent_digest: Arc<str>,
        in_flight_identity: BridgeAsyncInFlightRequestIdentity,
        counters: BridgeAsyncRequestIdentityCounters,
        canonical_basis: Arc<str>,
        digest: Arc<str>,
    ) -> Self {
        Self {
            bridge_runtime_key,
            runtime_custody: None,
            request_identity,
            lowered,
            basis_binding,
            signal_admission,
            request_intent_digest,
            in_flight_identity,
            counters,
            canonical_basis,
            digest,
        }
    }

    pub(crate) fn local_runtime_key(&self) -> Option<u64> {
        self.runtime_custody.as_ref().map(|custody| custody.key())
    }

    pub(crate) fn bridge_runtime_key(&self) -> u64 {
        self.bridge_runtime_key
    }

    pub(crate) fn runtime_custody(&self) -> &crate::signal_runtime::BridgeSignalRuntimeCustody {
        self.runtime_custody
            .as_ref()
            .expect("managed Signal request retains its Bridge runtime")
    }

    pub(crate) fn retain_runtime(
        mut self,
        custody: crate::signal_runtime::BridgeSignalRuntimeCustody,
    ) -> Self {
        assert_eq!(custody.key(), self.bridge_runtime_key);
        self.runtime_custody = Some(custody);
        self
    }

    pub(crate) fn inherit_runtime(self, prior: &Self) -> Option<Self> {
        if self.bridge_runtime_key != prior.bridge_runtime_key {
            return None;
        }
        Some(match &prior.runtime_custody {
            Some(custody) => self.retain_runtime(custody.clone()),
            None => self,
        })
    }

    pub fn bridge_runtime_identity(&self) -> BridgeAsyncRequestRuntimeIdentity {
        BridgeAsyncRequestRuntimeIdentity::new(self.bridge_runtime_key)
    }

    pub fn request_identity(&self) -> &BridgeAsyncRequestIdentity {
        &self.request_identity
    }

    pub fn request_identity_for_reporting(&self) -> &str {
        self.request_identity.as_str()
    }

    pub fn lowered(&self) -> &LoweredBridgeAsyncSourceDeclaration {
        &self.lowered
    }

    pub fn basis_binding(&self) -> &ValidatedBridgeAsyncRequestBasisBinding {
        &self.basis_binding
    }

    pub fn request_handle(&self) -> ResourceRequestHandle {
        self.signal_admission.handle()
    }

    pub fn attempt(&self) -> ResourceAttemptId {
        self.signal_admission.attempt()
    }

    pub(crate) fn signal_admission(&self) -> AdmittedResourceRequest {
        self.signal_admission
    }

    pub fn request_intent_digest(&self) -> &str {
        self.request_intent_digest.as_ref()
    }

    pub fn in_flight_identity(&self) -> &BridgeAsyncInFlightRequestIdentity {
        &self.in_flight_identity
    }

    pub fn counters(&self) -> &BridgeAsyncRequestIdentityCounters {
        &self.counters
    }

    pub fn canonical_basis(&self) -> &str {
        self.canonical_basis.as_ref()
    }

    pub fn digest(&self) -> &str {
        self.digest.as_ref()
    }
}
#[cfg(test)]
#[path = "identity_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;
