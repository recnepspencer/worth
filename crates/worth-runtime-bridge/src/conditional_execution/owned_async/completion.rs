use std::sync::Arc;

use crate::facade::{
    BridgeAsyncCompletionRejection, BridgeAsyncCompletionRejectionKind,
    ValidatedBridgeAsyncCompletionEnvelope,
};

use super::super::BridgeConditionalExecutionView;
use super::foreign_continuation_denial;

impl BridgeConditionalExecutionView<'_> {
    pub fn validate_owned_async_completion_envelope(
        &self,
        request: &super::super::BridgeOwnedAsyncRequestAdmission,
        raw: worth_signal::facade::RawCompletionEnvelope,
    ) -> Result<ValidatedBridgeAsyncCompletionEnvelope, BridgeAsyncCompletionRejection> {
        self.owned_async_ops()
            .validate_owned_async_completion_envelope(request, raw)
    }

    pub fn admit_owned_async_completion(
        &self,
        request: &super::super::BridgeOwnedAsyncRequestAdmission,
        validated: &ValidatedBridgeAsyncCompletionEnvelope,
    ) -> Result<super::super::BridgeOwnedAsyncCompletionAdmission, BridgeAsyncCompletionRejection>
    {
        self.owned_async_ops()
            .admit_owned_async_completion(request, validated)
    }

    pub fn admit_owned_async_effects_indeterminate(
        &self,
        observation: super::super::BridgeAsyncEffectsIndeterminateObservation,
    ) -> Result<super::super::BridgeOwnedAsyncCompletionAdmission, BridgeAsyncCompletionRejection>
    {
        self.owned_async_ops()
            .admit_owned_async_effects_indeterminate(observation)
    }

    pub(super) fn require_owned_async_request(
        &self,
        request: &super::super::BridgeOwnedAsyncRequestAdmission,
    ) -> Result<(), BridgeAsyncCompletionRejection> {
        self.owned_async_ops().require_owned_async_request(request)
    }
}

impl super::resource_step::OwnedAsyncOps<'_> {
    pub(super) fn validate_owned_async_completion_envelope(
        &self,
        request: &super::super::BridgeOwnedAsyncRequestAdmission,
        raw: worth_signal::facade::RawCompletionEnvelope,
    ) -> Result<ValidatedBridgeAsyncCompletionEnvelope, BridgeAsyncCompletionRejection> {
        self.require_owned_async_request(request)?;
        ValidatedBridgeAsyncCompletionEnvelope::validate(request.request(), raw)
    }

    pub(super) fn admit_owned_async_completion(
        &self,
        request: &super::super::BridgeOwnedAsyncRequestAdmission,
        validated: &ValidatedBridgeAsyncCompletionEnvelope,
    ) -> Result<super::super::BridgeOwnedAsyncCompletionAdmission, BridgeAsyncCompletionRejection>
    {
        self.require_owned_async_request(request)?;
        if validated.request_identity() != request.request().request_identity().as_str() {
            return Err(BridgeAsyncCompletionRejection::new(
                BridgeAsyncCompletionRejectionKind::EnvelopeHandleMismatch,
                "validated completion belongs to another owned request",
            ));
        }
        let (port, binding) = request.signal_parts();
        let report = port
            .admit_owned_async_completion(binding, validated.raw())
            .map_err(|denial| {
                BridgeAsyncCompletionRejection::new(
                    BridgeAsyncCompletionRejectionKind::SignalCompletionAdmissionUnavailable,
                    format!("Signal completion denied: {denial:?}"),
                )
            })?;
        Ok(super::super::BridgeOwnedAsyncCompletionAdmission::new(
            self.async_observation_authority,
            crate::source::map_owned_signal_report(
                request.request().clone(),
                validated.clone(),
                *report.report(),
            ),
            report,
        ))
    }

    pub(super) fn admit_owned_async_effects_indeterminate(
        &self,
        observation: super::super::BridgeAsyncEffectsIndeterminateObservation,
    ) -> Result<super::super::BridgeOwnedAsyncCompletionAdmission, BridgeAsyncCompletionRejection>
    {
        let (authority, request, port, binding, raw) = observation.into_parts();
        if !Arc::ptr_eq(&authority, self.async_observation_authority) {
            return Err(BridgeAsyncCompletionRejection::new(
                BridgeAsyncCompletionRejectionKind::ForeignOwnerObservationAuthority,
                "effects-indeterminate observation belongs to another owned runtime",
            ));
        }
        let validated = ValidatedBridgeAsyncCompletionEnvelope::validate(&request, raw)?;
        let report = port
            .admit_owned_async_completion(&binding, validated.raw())
            .map_err(|denial| {
                BridgeAsyncCompletionRejection::new(
                    BridgeAsyncCompletionRejectionKind::SignalCompletionAdmissionUnavailable,
                    format!("Signal completion denied: {denial:?}"),
                )
            })?;
        Ok(super::super::BridgeOwnedAsyncCompletionAdmission::new(
            self.async_observation_authority,
            crate::source::map_owned_signal_report(request, validated, *report.report())
                .from_owner_effects_indeterminate(
                crate::source::BridgeAsyncEffectsIndeterminateCompletion::from_owner_observation(),
            ),
            report,
        ))
    }

    pub(super) fn require_owned_async_request(
        &self,
        request: &super::super::BridgeOwnedAsyncRequestAdmission,
    ) -> Result<(), BridgeAsyncCompletionRejection> {
        if request.is_owned_by(self.async_observation_authority) {
            Ok(())
        } else {
            Err(foreign_continuation_denial())
        }
    }
}
