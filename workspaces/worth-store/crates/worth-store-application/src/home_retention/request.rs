//! Whole-frontier retention with explicit custody and caller-funded expiry.
use super::{lease_state, payload, policy, root_pin, DurableHomeRetention};
use worth_execution::ExecutionRequest;
use worth_runtime_world::facade::{
    HomeRootManifest, LeaseTransition, PinId, PinSpec, RetentionPortDenial,
};
use worth_store::physical_runtime::stability::durable_pins::PhysicalRootPinRequestDenial;

#[derive(Debug)]
pub enum ApplicationFrontierRetentionDenial {
    Unavailable(RetentionPortDenial),
    Pin(PhysicalRootPinRequestDenial),
    /// The pin exists, but its sealed manifest needs another observation.
    Manifest {
        pin: PinId,
        cause: RetentionPortDenial,
    },
}

type Denial = ApplicationFrontierRetentionDenial;

impl std::fmt::Display for Denial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable(cause) => cause.fmt(formatter),
            Self::Pin(cause) => cause.fmt(formatter),
            Self::Manifest { pin, cause } => write!(
                formatter,
                "manifest for Store pin {}: {cause}",
                pin.ordinal()
            ),
        }
    }
}

impl std::error::Error for Denial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(match self {
            Self::Unavailable(cause) | Self::Manifest { cause, .. } => cause,
            Self::Pin(cause) => cause,
        })
    }
}

impl DurableHomeRetention {
    /// A durable pin is released explicitly with another caller request.
    pub fn capture_and_pin_frontier_in(
        &self,
        request: &ExecutionRequest<'_, '_>,
        spec: PinSpec,
    ) -> Result<(PinId, HomeRootManifest), Denial> {
        super::review::require_caller_scope(spec.scope).map_err(Denial::Unavailable)?;
        if let Some(parent) = spec.parent_pin {
            let scope = self
                .scope_of(parent)
                .map_err(Denial::Unavailable)?
                .ok_or(Denial::Unavailable(RetentionPortDenial::ParentPinNotActive))?;
            super::review::require_caller_scope(scope).map_err(Denial::Unavailable)?;
        }
        let pins = self.pins().map_err(Denial::Unavailable)?;
        let recorded = payload::encode(
            self.inner.incarnation,
            self.inner.program_digest,
            spec.scope,
        );
        let receipt = pins
            .pin_current_in(
                request,
                spec.parent_pin.map(root_pin),
                policy(spec.nested_drop_policy),
                &recorded,
                Self::write().map_err(Denial::Unavailable)?,
            )
            .map_err(Denial::Pin)?;
        let pin = PinId::from_retention_owner(receipt.pin().ordinal());
        let manifest = self
            .manifest_of(&pins, receipt.pin())
            .map_err(|cause| Denial::Manifest { pin, cause })?;
        Ok((pin, manifest))
    }

    pub fn expire_lease_in(
        &self,
        request: &ExecutionRequest<'_, '_>,
        pin: PinId,
    ) -> Result<LeaseTransition, Denial> {
        request
            .consult()
            .map_err(|cause| Denial::Unavailable(RetentionPortDenial::RequestStopped(cause)))?;
        let pins = self.pins().map_err(Denial::Unavailable)?;
        let root = root_pin(pin);
        let Some(scope) = self.scope_of(pin).map_err(Denial::Unavailable)? else {
            return match pins.state(root) {
                Some(worth_store::pin_table::RootPinState::Expired) => Ok(LeaseTransition::new(
                    pin,
                    worth_runtime_world::facade::LeaseState::Expired,
                )),
                _ => Err(Denial::Unavailable(RetentionPortDenial::PinNotFound)),
            };
        };
        super::review::require_caller_scope(scope).map_err(Denial::Unavailable)?;
        let state = pins
            .expire_in(request, root, Self::write().map_err(Denial::Unavailable)?)
            .map_err(Denial::Pin)?;
        Ok(LeaseTransition::new(pin, lease_state(state)))
    }
}
