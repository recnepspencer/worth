//! The desk's two front doors. Buyers reach the identity provider's
//! `/auth` and OAuth routes and their orders through one, admitted on
//! their browser session's token; the ERP plugins reach the completion
//! route, their webhook providers and the orders they sync through the
//! other, admitted only on a plugin workload's PQ-hybrid token. Each
//! reader sees the orders as its own grants and purpose disclose them.
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use worth::http::{HttpLimits, WorthHttpServer};
use worth::platform::sso::TokenPolicy;
use worth::worker::PluginHost;

use crate::desk::PurchaseDesk;
use crate::integration::{PriceMount, ShipmentMount};
use crate::program::{Desk, Erp, Workshop};
use crate::Error;

/// Where a buyer lists the orders it sees.
pub const BUYER_ORDERS_PATH: &str = "/desk/purchase-orders";
/// Where a plugin lists the orders its purpose sees.
pub const ERP_ORDERS_PATH: &str = "/erp/purchase-orders";
/// Where the ERP posts shipment events.
pub const SHIPMENTS_PATH: &str = "/webhooks/erp";
/// Where the ERP posts price changes beyond tolerance.
pub const PRICES_PATH: &str = "/webhooks/erp-price";

impl PurchaseDesk {
    /// The buyers' front door: the identity provider's routes and the
    /// orders, admitted on a browser session's token.
    pub fn buyer_server(&self) -> Result<WorthHttpServer<Workshop>, Error> {
        let mut routes = Desk::router()?;
        let issuer = self.issuer.clone();
        routes.step_up(move |principal, challenge, credential| {
            let bytes = URL_SAFE_NO_PAD.decode(credential).ok()?;
            worth::platform::sso::StepUpAssertion::decode(&bytes)
                .ok()?
                .prove(
                    &issuer,
                    principal,
                    challenge.intent(),
                    challenge.coverage().iter().copied(),
                )
        });
        self.sso().mount(&mut routes)?;
        let tokens = self.sso().authenticator();
        Ok(WorthHttpServer::new(
            self.home().clone(),
            routes,
            tokens,
            HttpLimits::default(),
        )?)
    }

    /// The plugins' front door: completions, the providers mounted, and
    /// the orders, admitted only on a token one of this home's plugin
    /// workloads was issued and has not lost.
    pub fn integration_server(
        &self,
        shipments: &ShipmentMount,
        prices: &PriceMount,
    ) -> Result<WorthHttpServer<Workshop>, Error> {
        let mut routes = Erp::router()?;
        self.completions()?.mount(&mut routes)?;
        shipments.route(&mut routes, SHIPMENTS_PATH)?;
        prices.route(&mut routes, PRICES_PATH)?;
        let audience = PluginHost::audience(self.home());
        let tokens = self
            .sso()
            .identity()
            .authenticator(TokenPolicy::HybridPqOnly, &audience);
        let defaults = HttpLimits::default();
        let limits = HttpLimits {
            max_body_bytes: defaults.max_body_bytes.max(routes.required_body_bytes()),
            ..defaults
        };
        Ok(WorthHttpServer::new(
            self.home().clone(),
            routes,
            tokens,
            limits,
        )?)
    }
}
