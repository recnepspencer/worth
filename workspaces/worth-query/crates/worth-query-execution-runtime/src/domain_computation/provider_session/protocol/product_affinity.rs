/// Product authority carried by the existing provider-session protocol.
///
/// Standalone managed runs have no application product. Application runs must
/// replace that posture with the exact selected-product lease before the
/// provider can mint a session token.
use std::sync::Arc;
use worth_runtime_bridge::facade::RelationalBridgeObservationLease;
use worth_runtime_world::facade::ProductBranchObservation;

pub struct WorthQueryProviderProductObservation {
    observation: ProductBranchObservation,
    _bridge_source: Arc<RelationalBridgeObservationLease>,
}

impl WorthQueryProviderProductObservation {
    pub(crate) fn new(
        observation: ProductBranchObservation,
        bridge_source: Arc<RelationalBridgeObservationLease>,
    ) -> Self {
        Self {
            observation,
            _bridge_source: bridge_source,
        }
    }

    pub(super) fn observation(&self) -> &ProductBranchObservation {
        &self.observation
    }
}

pub(crate) enum WorthQueryProviderProductAffinity {
    Standalone,
    Application(WorthQueryProviderProductObservation),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryProviderTerminalProductAffinity {
    Standalone,
    Application(crate::basis::WorthQueryProductBranchReadIdentity),
}

impl WorthQueryProviderProductAffinity {
    pub(super) const fn standalone() -> Self {
        Self::Standalone
    }

    pub(super) const fn application(product: WorthQueryProviderProductObservation) -> Self {
        Self::Application(product)
    }

    pub(super) fn terminal(&self) -> WorthQueryProviderTerminalProductAffinity {
        match self {
            Self::Standalone => WorthQueryProviderTerminalProductAffinity::Standalone,
            Self::Application(product) => WorthQueryProviderTerminalProductAffinity::Application(
                crate::basis::WorthQueryProductBranchReadIdentity::from_observation(
                    product.observation(),
                ),
            ),
        }
    }
}

impl WorthQueryProviderTerminalProductAffinity {
    pub fn application_product_identity(
        &self,
    ) -> Option<&crate::basis::WorthQueryProductBranchReadIdentity> {
        match self {
            Self::Standalone => None,
            Self::Application(product) => Some(product),
        }
    }
}
