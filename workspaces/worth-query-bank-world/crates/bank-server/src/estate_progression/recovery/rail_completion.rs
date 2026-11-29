//! A completed estate transport response awaits an authenticated callback.

use worth_query_host::facade::primary_graph::{
    WorthQueryExternalDispatchPostureKind, WorthQueryRecoveryHandleDenial,
    WorthQueryRecoveryHandleDenialKind,
};

use super::{BankCommitRecoveryHandle, BankEstateProgressionDenial};
use crate::BankIdentityRuntime;

impl BankIdentityRuntime {
    pub(super) fn require_unsettled_estate_dispatch(
        &self,
        handle: &BankCommitRecoveryHandle,
    ) -> Result<(), BankEstateProgressionDenial> {
        let binding = handle.query().binding();
        let Some(outbox) = binding.dispatch_outbox() else {
            return Ok(());
        };
        if outbox
            .inbound()
            .and_then(|route| route.completion_operation())
            .is_none()
            || binding.provider_posture_kind()
                != Some(WorthQueryExternalDispatchPostureKind::Completed)
        {
            return Ok(());
        }
        // Use Query's original dispatch observation and the exact verifier's
        // terminal observation. Neither authorizes a second physical contact.
        let published = self.estate_completion_route.get().is_some_and(|route| {
            self.observe_estate_rail_completion(route, *outbox.correlation().bytes())
                .is_some()
        });
        let kind = if published {
            WorthQueryRecoveryHandleDenialKind::AlreadyCompleted
        } else {
            WorthQueryRecoveryHandleDenialKind::CompletionPublicationPending
        };
        Err(BankEstateProgressionDenial::from_recovery(
            WorthQueryRecoveryHandleDenial::new(kind),
        ))
    }
}
