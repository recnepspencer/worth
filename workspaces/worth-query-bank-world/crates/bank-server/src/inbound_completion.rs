//! Bank's fixed rail completion routes over Query's installed owners.

mod estate_verification;
pub(crate) use estate_verification::rail_completion_principal;
pub(crate) use estate_verification::VerifyDeathNoticeHandler;

use std::num::NonZeroUsize;
use std::sync::Arc;

use bank_domain::schema::{ApprovePaymentOperation, NotifyDeathEstateOperation};
use worth_query_host::facade::admission::authenticated_principal::WorthQueryRequestScope;
use worth_query_host::facade::primary_graph::{
    WorthQueryInboundAdmissionDenial, WorthQueryInboundCostObservation,
    WorthQueryInboundMaintenanceReport, WorthQueryInboundOccurrenceVerifier,
    WorthQueryInboundReceipt, WorthQueryInboundTerminalObservation,
    WorthQueryInboundVerifierHandle, WorthQueryInboundVerifierInstallationDenial,
};

use crate::BankIdentityRuntime;

/// Opaque installation selected by the Bank process, never by callback bytes.
#[derive(Clone)]
pub struct BankEstateRailCompletionRoute {
    handle: WorthQueryInboundVerifierHandle,
}

/// The payment route selects only the declared settlement effect.
pub struct BankPaymentRailCompletionRoute {
    handle: WorthQueryInboundVerifierHandle,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BankEstateRailCompletionInstallationDenial {
    OperationUnavailable,
    AuthenticationUnavailable,
    Verifier(WorthQueryInboundVerifierInstallationDenial),
}

impl BankIdentityRuntime {
    pub fn install_payment_rail_completion_verifier(
        &self,
        verifier: Arc<dyn WorthQueryInboundOccurrenceVerifier>,
    ) -> Result<BankPaymentRailCompletionRoute, BankEstateRailCompletionInstallationDenial> {
        let operation = self
            .application_runtime()
            .installed_schema()
            .installed_operation(ApprovePaymentOperation::reference())
            .map_err(|_| BankEstateRailCompletionInstallationDenial::OperationUnavailable)?;
        let handle = self
            .application_runtime()
            .install_inbound_occurrence_verifier(&operation, verifier)
            .map_err(BankEstateRailCompletionInstallationDenial::Verifier)?;
        Ok(BankPaymentRailCompletionRoute { handle })
    }

    pub fn receive_payment_rail_completion(
        &self,
        route: &BankPaymentRailCompletionRoute,
        envelope: &[u8],
        request: &WorthQueryRequestScope,
    ) -> Result<WorthQueryInboundReceipt, WorthQueryInboundAdmissionDenial> {
        self.inbound()
            .receive(&route.handle, envelope, request)
            .execute()
    }

    pub fn observe_payment_rail_completion(
        &self,
        route: &BankPaymentRailCompletionRoute,
        correlation_token: [u8; 32],
    ) -> Option<WorthQueryInboundTerminalObservation> {
        self.application_runtime()
            .observe_inbound_terminal(&route.handle, correlation_token)
    }

    pub fn next_payment_rail_completion_wake(
        &self,
        route: &BankPaymentRailCompletionRoute,
    ) -> Option<worth_execution::MonotonicDeadline> {
        self.inbound().next_wake(&route.handle)
    }

    pub fn observe_payment_rail_completion_cost(
        &self,
        route: &BankPaymentRailCompletionRoute,
    ) -> Option<WorthQueryInboundCostObservation> {
        self.application_runtime()
            .observe_inbound_cost(&route.handle)
    }

    pub fn maintain_payment_rail_completion(
        &self,
        route: &BankPaymentRailCompletionRoute,
        request: &WorthQueryRequestScope,
    ) -> Result<WorthQueryInboundMaintenanceReport, WorthQueryInboundAdmissionDenial> {
        self.inbound().maintain(
            &route.handle,
            NonZeroUsize::new(4).expect("fixed positive maintenance batch"),
            request,
        )
    }

    pub fn install_estate_rail_completion_verifier(
        &self,
        verifier: Arc<dyn WorthQueryInboundOccurrenceVerifier>,
    ) -> Result<BankEstateRailCompletionRoute, BankEstateRailCompletionInstallationDenial> {
        let operation = self
            .application_runtime()
            .installed_schema()
            .installed_operation(NotifyDeathEstateOperation::reference())
            .map_err(|_| BankEstateRailCompletionInstallationDenial::OperationUnavailable)?;
        let handle = estate_verification::install(
            self.application_runtime(),
            self.request_clock().clone(),
            &operation,
            verifier,
        )?;
        let route = BankEstateRailCompletionRoute { handle };
        // Query permits one successful installation of this operation's
        // verifier. Keep its observation handle for estate recovery requests.
        let _ = self.estate_completion_route.set(route.clone());
        Ok(route)
    }

    pub fn receive_estate_rail_completion(
        &self,
        route: &BankEstateRailCompletionRoute,
        envelope: &[u8],
        request: &WorthQueryRequestScope,
    ) -> Result<WorthQueryInboundReceipt, WorthQueryInboundAdmissionDenial> {
        self.inbound()
            .receive(&route.handle, envelope, request)
            .execute()
    }

    pub fn observe_estate_rail_completion(
        &self,
        route: &BankEstateRailCompletionRoute,
        correlation_token: [u8; 32],
    ) -> Option<WorthQueryInboundTerminalObservation> {
        self.application_runtime()
            .observe_inbound_terminal(&route.handle, correlation_token)
    }

    pub fn next_estate_rail_completion_wake(
        &self,
        route: &BankEstateRailCompletionRoute,
    ) -> Option<worth_execution::MonotonicDeadline> {
        self.inbound().next_wake(&route.handle)
    }

    pub fn observe_estate_rail_completion_cost(
        &self,
        route: &BankEstateRailCompletionRoute,
    ) -> Option<WorthQueryInboundCostObservation> {
        self.application_runtime()
            .observe_inbound_cost(&route.handle)
    }

    /// Advance retained custody through this installed route after the source
    /// envelope expires. The Query owner selects a bounded batch internally.
    pub fn maintain_estate_rail_completion(
        &self,
        route: &BankEstateRailCompletionRoute,
        request: &WorthQueryRequestScope,
    ) -> Result<WorthQueryInboundMaintenanceReport, WorthQueryInboundAdmissionDenial> {
        self.inbound().maintain(
            &route.handle,
            NonZeroUsize::new(4).expect("fixed positive maintenance batch"),
            request,
        )
    }
}
