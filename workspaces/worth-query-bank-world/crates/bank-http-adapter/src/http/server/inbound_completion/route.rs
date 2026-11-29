//! Fixed route installation and private translation to a signed custody ACK.

use std::io;
use std::sync::Arc;

use bank_server::{
    BankEstateRailCompletionRoute, BankIdentityRuntime, BankPaymentRailCompletionRoute,
};
use ed25519_dalek::SigningKey;
use worth_execution::MonotonicDeadline;
use worth_query_host::facade::admission::authenticated_principal::WorthQueryRequestScope;
use worth_query_host::facade::primary_graph::{
    WorthQueryInboundAdmissionDenial, WorthQueryInboundCostObservation,
    WorthQueryInboundMaintenanceReport, WorthQueryInboundPermanentDenialKind,
    WorthQueryInboundReceiptPosture, WorthQueryInboundTerminalObservation,
    WorthQueryInboundVerificationDenial,
};

use super::configuration::BankRailCompletionServerInstallation;
use crate::http::protocol::inbound_completion::{
    completion_protocol_for_selection, sign_custody_ack, BankCustodyAckPosture,
    CompletionWireDenial, RailCompletionProtocol,
};
use crate::AuthentikBankIdentity;

pub(in crate::http::server) trait BankRailCompletionRuntime:
    Send + Sync + 'static
{
    fn runtime(&self) -> &BankIdentityRuntime;
}

impl BankRailCompletionRuntime for AuthentikBankIdentity {
    fn runtime(&self) -> &BankIdentityRuntime {
        self.runtime()
    }
}

impl BankRailCompletionRuntime for BankIdentityRuntime {
    fn runtime(&self) -> &BankIdentityRuntime {
        self
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(in crate::http::server) struct BankRailMaintenancePool {
    pub(super) signed_available_before: usize,
    pub(super) signed_selected: usize,
    pub(super) transport_available_before: usize,
    pub(super) transport_selected: usize,
}

#[derive(Clone, Debug, Default)]
pub(in crate::http::server) struct BankRailMaintenanceBatch {
    pub(in crate::http::server) selected: usize,
    /// Estate and payment each retain independent signed and transport work.
    pub(in crate::http::server) pools: [BankRailMaintenancePool; 2],
    pub(in crate::http::server) advanced: usize,
    pub(in crate::http::server) performed: usize,
    pub(in crate::http::server) blocked: usize,
    pub(in crate::http::server) reclaimed: u64,
    pub(in crate::http::server) remaining: usize,
    pub(in crate::http::server) outstanding_dispatches: u64,
    pub(in crate::http::server) retained_accepted_occurrences: u64,
    pub(in crate::http::server) unavailable_routes: u8,
    pub(in crate::http::server) next_wake: Option<MonotonicDeadline>,
}

impl From<WorthQueryInboundMaintenanceReport> for BankRailMaintenanceBatch {
    fn from(report: WorthQueryInboundMaintenanceReport) -> Self {
        Self {
            selected: report.selected(),
            pools: [
                BankRailMaintenancePool {
                    signed_available_before: report.signed_available_before(),
                    signed_selected: report.signed_selected(),
                    transport_available_before: report.transport_available_before(),
                    transport_selected: report.transport_selected(),
                },
                BankRailMaintenancePool::default(),
            ],
            advanced: report.advanced(),
            performed: report.performed(),
            blocked: report.blocked(),
            reclaimed: report.reclaimed(),
            remaining: report.remaining(),
            outstanding_dispatches: 0,
            retained_accepted_occurrences: 0,
            unavailable_routes: 0,
            next_wake: None,
        }
    }
}

pub(in crate::http::server) trait BankRailCompletionRoute:
    Send + Sync
{
    fn request_clock(
        &self,
    ) -> worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;
    fn receive_and_sign(
        &self,
        envelope: &[u8],
        request: &WorthQueryRequestScope,
    ) -> Result<BankSignedCustodyOutcome, WorthQueryInboundAdmissionDenial>;
    fn observe_terminal(
        &self,
        correlation_token: [u8; 32],
    ) -> Option<WorthQueryInboundTerminalObservation>;
    fn observe_estate_cost(&self) -> Option<WorthQueryInboundCostObservation> {
        None
    }
    fn maintain_custody(
        &self,
        request: &WorthQueryRequestScope,
    ) -> Result<BankRailMaintenanceBatch, WorthQueryInboundAdmissionDenial>;
}

pub(in crate::http::server) enum BankSignedCustodyOutcome {
    AcceptedNoMaintenance(Vec<u8>),
    AcceptedNeedsMaintenance(Vec<u8>),
    PermanentlyDenied(Vec<u8>),
}

impl BankSignedCustodyOutcome {
    pub(in crate::http::server) fn requires_maintenance(&self) -> bool {
        matches!(self, Self::AcceptedNeedsMaintenance(_))
    }

    pub(in crate::http::server) fn into_ack(self) -> Vec<u8> {
        match self {
            Self::AcceptedNoMaintenance(ack)
            | Self::AcceptedNeedsMaintenance(ack)
            | Self::PermanentlyDenied(ack) => ack,
        }
    }
}

struct InstalledRoute<A> {
    application: Arc<A>,
    estate: BankEstateRailCompletionRoute,
    payment: BankPaymentRailCompletionRoute,
    ack_signer: SigningKey,
}

fn combine_maintenance(
    estate: Result<BankRailMaintenanceBatch, WorthQueryInboundAdmissionDenial>,
    payment: Result<BankRailMaintenanceBatch, WorthQueryInboundAdmissionDenial>,
) -> Result<BankRailMaintenanceBatch, WorthQueryInboundAdmissionDenial> {
    let unavailable_routes = u8::from(estate.is_err()) + u8::from(payment.is_err());
    let estate = estate.unwrap_or_default();
    let payment = payment.unwrap_or_default();
    Ok(BankRailMaintenanceBatch {
        selected: estate.selected + payment.selected,
        pools: [estate.pools[0], payment.pools[0]],
        advanced: estate.advanced + payment.advanced,
        performed: estate.performed + payment.performed,
        blocked: estate.blocked + payment.blocked,
        reclaimed: estate.reclaimed + payment.reclaimed,
        remaining: estate.remaining + payment.remaining,
        outstanding_dispatches: 0,
        retained_accepted_occurrences: 0,
        unavailable_routes,
        next_wake: None,
    })
}

impl<A: BankRailCompletionRuntime> BankRailCompletionRoute for InstalledRoute<A> {
    fn observe_estate_cost(&self) -> Option<WorthQueryInboundCostObservation> {
        self.application
            .runtime()
            .observe_estate_rail_completion_cost(&self.estate)
    }

    fn maintain_custody(
        &self,
        request: &WorthQueryRequestScope,
    ) -> Result<BankRailMaintenanceBatch, WorthQueryInboundAdmissionDenial> {
        let estate = self
            .application
            .runtime()
            .maintain_estate_rail_completion(&self.estate, request)
            .map(BankRailMaintenanceBatch::from);
        let payment = self
            .application
            .runtime()
            .maintain_payment_rail_completion(&self.payment, request)
            .map(BankRailMaintenanceBatch::from);
        let mut batch = combine_maintenance(estate, payment)?;
        batch.next_wake = MonotonicDeadline::meet_optional(
            self.application
                .runtime()
                .next_estate_rail_completion_wake(&self.estate),
            self.application
                .runtime()
                .next_payment_rail_completion_wake(&self.payment),
        );
        for cost in [
            self.application
                .runtime()
                .observe_estate_rail_completion_cost(&self.estate),
            self.application
                .runtime()
                .observe_payment_rail_completion_cost(&self.payment),
        ] {
            match cost {
                Some(cost) => {
                    batch.outstanding_dispatches = batch
                        .outstanding_dispatches
                        .saturating_add(cost.outstanding_dispatches());
                    batch.retained_accepted_occurrences = batch
                        .retained_accepted_occurrences
                        .saturating_add(cost.accepted_occurrences());
                }
                None => {
                    batch.unavailable_routes = batch.unavailable_routes.saturating_add(1).min(2)
                }
            }
        }
        Ok(batch)
    }

    fn observe_terminal(
        &self,
        correlation_token: [u8; 32],
    ) -> Option<WorthQueryInboundTerminalObservation> {
        self.application
            .runtime()
            .observe_estate_rail_completion(&self.estate, correlation_token)
            .or_else(|| {
                self.application
                    .runtime()
                    .observe_payment_rail_completion(&self.payment, correlation_token)
            })
    }

    fn request_clock(
        &self,
    ) -> worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock
    {
        self.application.runtime().request_clock().clone()
    }

    fn receive_and_sign(
        &self,
        envelope: &[u8],
        request: &WorthQueryRequestScope,
    ) -> Result<BankSignedCustodyOutcome, WorthQueryInboundAdmissionDenial> {
        let result =
            match completion_protocol_for_selection(envelope).map_err(|denial| match denial {
                CompletionWireDenial::Oversized => WorthQueryInboundAdmissionDenial::Oversized,
                _ => WorthQueryInboundAdmissionDenial::Verification(
                    WorthQueryInboundVerificationDenial::Malformed,
                ),
            })? {
                RailCompletionProtocol::EstateDeathNotice => self
                    .application
                    .runtime()
                    .receive_estate_rail_completion(&self.estate, envelope, request),
                RailCompletionProtocol::ApprovedPaymentSettlement => self
                    .application
                    .runtime()
                    .receive_payment_rail_completion(&self.payment, envelope, request),
            };
        let receipt = match result {
            Ok(receipt) => receipt,
            Err(WorthQueryInboundAdmissionDenial::AuthenticatedPermanent(proof)) => {
                let posture = match proof.kind() {
                    WorthQueryInboundPermanentDenialKind::MessageIdentityConflict
                    | WorthQueryInboundPermanentDenialKind::CorrelationAlreadyOwned => {
                        BankCustodyAckPosture::PermanentDenied
                    }
                    WorthQueryInboundPermanentDenialKind::CallbackRejected => {
                        return Err(WorthQueryInboundAdmissionDenial::AuthenticatedPermanent(
                            proof,
                        ));
                    }
                };
                return Ok(BankSignedCustodyOutcome::PermanentlyDenied(
                    sign_custody_ack(
                        proof.envelope_digest(),
                        *proof.message_identity(),
                        posture,
                        &self.ack_signer,
                    ),
                ));
            }
            Err(denial) => return Err(denial),
        };
        let posture = match receipt.posture() {
            WorthQueryInboundReceiptPosture::AcceptedPending => {
                BankCustodyAckPosture::AcceptedPending
            }
            WorthQueryInboundReceiptPosture::AlreadyAccepted => {
                BankCustodyAckPosture::AlreadyAccepted
            }
            WorthQueryInboundReceiptPosture::Performed => BankCustodyAckPosture::Performed,
            WorthQueryInboundReceiptPosture::AlreadyCompleted => {
                BankCustodyAckPosture::AlreadyCompleted
            }
            WorthQueryInboundReceiptPosture::Rejected => {
                return Err(WorthQueryInboundAdmissionDenial::AuthenticatedPermanent(
                    receipt
                        .rejection()
                        .expect("a rejected receipt carries refusal evidence"),
                ));
            }
        };
        let retained_work = receipt.requires_maintenance_cue();
        let ack = sign_custody_ack(
            receipt.envelope_digest(),
            *receipt.message_identity(),
            posture,
            &self.ack_signer,
        );
        Ok(if retained_work {
            BankSignedCustodyOutcome::AcceptedNeedsMaintenance(ack)
        } else {
            BankSignedCustodyOutcome::AcceptedNoMaintenance(ack)
        })
    }
}

pub(in crate::http::server) fn install<A: BankRailCompletionRuntime>(
    application: Arc<A>,
    configuration: BankRailCompletionServerInstallation,
) -> io::Result<Arc<dyn BankRailCompletionRoute>> {
    let estate = application
        .runtime()
        .install_estate_rail_completion_verifier(configuration.estate_verifier())
        .map_err(|_| io::Error::other("rail completion installation refused."))?;
    let payment = application
        .runtime()
        .install_payment_rail_completion_verifier(Arc::new(configuration.payment_verifier()))
        .map_err(|_| io::Error::other("Payment completion installation was refused."))?;
    Ok(Arc::new(InstalledRoute {
        application,
        estate,
        payment,
        ack_signer: configuration.ack_signer(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_failed_operation_does_not_discard_the_other_maintenance_report() {
        let estate = BankRailMaintenanceBatch {
            selected: 4,
            pools: [
                BankRailMaintenancePool {
                    signed_available_before: 4,
                    signed_selected: 4,
                    ..Default::default()
                },
                BankRailMaintenancePool::default(),
            ],
            ..Default::default()
        };
        let payment = BankRailMaintenanceBatch {
            selected: 1,
            pools: [
                BankRailMaintenancePool {
                    transport_available_before: 1,
                    transport_selected: 1,
                    ..Default::default()
                },
                BankRailMaintenancePool::default(),
            ],
            performed: 1,
            ..Default::default()
        };
        let combined = combine_maintenance(Ok(estate.clone()), Ok(payment.clone())).unwrap();
        assert_eq!(combined.pools[0].signed_selected, 4);
        assert_eq!(combined.pools[1].transport_selected, 1);
        let denial = WorthQueryInboundAdmissionDenial::RecoveryUnavailable;
        let payment_only = combine_maintenance(Err(denial), Ok(payment)).unwrap();
        assert_eq!(payment_only.performed, 1);
        assert_eq!(payment_only.pools[1].transport_selected, 1);
        assert_eq!(payment_only.unavailable_routes, 1);
        let estate_only = combine_maintenance(
            Ok(estate),
            Err(WorthQueryInboundAdmissionDenial::RecoveryUnavailable),
        )
        .unwrap();
        assert_eq!(estate_only.pools[0].signed_selected, 4);
        assert_eq!(estate_only.unavailable_routes, 1);
        let neither = combine_maintenance(
            Err(WorthQueryInboundAdmissionDenial::RecoveryUnavailable),
            Err(WorthQueryInboundAdmissionDenial::RecoveryUnavailable),
        )
        .unwrap();
        assert_eq!(neither.unavailable_routes, 2);
        assert_eq!(neither.remaining, 0, "known count excludes failed routes");
    }
}
