//! Court fixture for a completion authenticated against committed Bank provenance.

pub use std::sync::Arc;

pub use bank_external_rail::test_control::FaultScript;
pub use bank_external_rail::LedgerStatus;
pub use bank_server::{BankEstateProgressionDenial, WorthQueryRecoveryHandleDenialKind};
pub use worth_foundational::facade::{BoundaryProtocolIdentity, BoundaryProtocolVersion};
pub use worth_query_host::facade::primary_graph::{
    WorthQueryInboundOccurrenceClaims, WorthQueryInboundOccurrenceVerifier,
    WorthQueryInboundVerificationDenial,
};
pub use worth_query_host::facade::publication::application_aftermath::WorthQueryPublishedExternalEffectPostureKind;

pub use super::phase8_cross_gate::world;
pub use crate::facade::support::request_scope;

/// Stand-in at the installed authentication boundary. Correlation and payload
/// are the values independently bound to the original Bank outbox.
pub struct EstateRailSource(bank_server::BankCommittedDispatchOutboxObservation);

pub fn install_completion_source(
    bank: &bank_server::BankIdentityRuntime,
    receipt: &bank_server::BankCommitReceipt,
) -> bank_server::BankEstateRailCompletionRoute {
    let outbox = bank
        .with_application_advancement(&request_scope(), |phase| {
            bank.observe_committed_dispatch_outbox(&phase, receipt)
        })
        .unwrap()
        .unwrap()
        .unwrap();
    bank.install_estate_rail_completion_verifier(Arc::new(EstateRailSource(outbox)))
        .expect("the estate rail source installs once")
}

pub fn deliver_completion(
    bank: &bank_server::BankIdentityRuntime,
    route: &bank_server::BankEstateRailCompletionRoute,
) -> worth_query_host::facade::primary_graph::WorthQueryInboundReceiptPosture {
    use worth_query_host::facade::admission::authenticated_principal::{
        WorthQueryCancellationSource, WorthQueryRequestScope,
    };
    let scope = WorthQueryRequestScope::new(
        None,
        WorthQueryCancellationSource::new().token(),
        bank.request_clock().clone(),
    );
    bank.receive_estate_rail_completion(route, b"estate-completion", &scope)
        .expect("the authenticated completion reaches its original outbox")
        .posture()
}

impl WorthQueryInboundOccurrenceVerifier for EstateRailSource {
    fn audience(&self) -> &str {
        "bank-estate-completion-court"
    }

    fn source_identity(&self) -> &str {
        "rail-primary"
    }

    fn protocol_identity(&self) -> &BoundaryProtocolIdentity {
        self.0.protocol_identity()
    }

    fn protocol_version(&self) -> BoundaryProtocolVersion {
        self.0.protocol_version()
    }

    fn verify(
        &self,
        envelope: &[u8],
        now: u64,
        _: std::num::NonZeroU64,
    ) -> Result<WorthQueryInboundOccurrenceClaims, WorthQueryInboundVerificationDenial> {
        assert_eq!(envelope, b"estate-completion");
        Ok(WorthQueryInboundOccurrenceClaims {
            audience: self.audience().into(),
            source_identity: self.source_identity().into(),
            key_epoch: 1,
            message_identity: [3; 32],
            signed_meaning_digest: [4; 32],
            issued_at_unix_seconds: now,
            expires_at_unix_seconds: now + 60,
            protocol_identity: self.protocol_identity().clone(),
            protocol_version: self.protocol_version(),
            correlation_family: self.0.correlation_family().into(),
            correlation_token: *self.0.correlation(),
            payload: self.0.payload().to_vec(),
        })
    }
}
