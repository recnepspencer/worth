use super::super::{signal_port::BridgeConditionalSignalPort, BridgeConditionalExecutionView};
use super::{
    BridgeOwnedAsyncManagedDenial as Denial, BridgeOwnedAsyncManagedRequestAdmission as Custodian,
};

impl BridgeConditionalExecutionView<'_> {
    pub fn finish_managed_owned_async_wake_cleanup(
        &self,
        owner: &mut Custodian,
    ) -> Result<(), Denial> {
        self.owned_async_ops()
            .finish_managed_owned_async_wake_cleanup(owner)
    }
}

impl Custodian {
    pub(super) fn retain_native_progress(
        &mut self,
        port: BridgeConditionalSignalPort,
        business: Option<crate::facade::BridgeAsyncRequestAdmissionRequest>,
    ) -> Result<(), Denial> {
        // Native has already retained its exact origin, occurrence and any debt.
        // Install the matching port before fallible descriptive Bridge assembly.
        self.port = port;
        self.request = None;
        if let Some(business) = business {
            self.business = Some(business);
        }
        self.refresh_receipt();
        match self.refusal() {
            Some(cause) => Err(cause),
            None => Ok(()),
        }
    }
}

impl super::resource_step::OwnedAsyncOps<'_> {
    pub(super) fn finish_managed_owned_async_wake_cleanup(
        &self,
        owner: &mut Custodian,
    ) -> Result<(), Denial> {
        owner.require_owner(self.async_observation_authority)?;
        owner
            .port
            .finish_managed_owned_async_wake_cleanup(&mut owner.native)
            .map_err(Denial::Service)?;
        owner.refresh_receipt();
        match owner.refusal() {
            Some(cause) => Err(cause),
            None => Ok(()),
        }
    }
}
