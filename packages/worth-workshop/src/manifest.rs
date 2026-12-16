//! The manifests the ERP's publisher signs: what each plugin may hold.
//! The sync plugin commits on `MAIN` and owns the shipment provider; the
//! pricing plugin enters `MAIN` only to read, and its price changes land
//! on intakes under [`PRICE_INTAKES`](crate::PRICE_INTAKES).
use worth_jobs::{
    GrantSpec, PluginAdmission, PluginManifestSpec, WebhookRouteSpec, WorthJob, WorthWebhook,
};
use worth_query_host::{Ability, GrantTarget, Rights, MAIN};
use worth_sso::HybridVerifyingKey;

use crate::erp::{ErpPrices, ErpShipments, SyncPurchaseOrderToErp};
use crate::program::{ERP_PRICING, ERP_SYNC, ORDERS};

/// The orders' rows, read and written; every field outside an admission's
/// declared writes stays closed to it all the same.
fn orders() -> GrantSpec {
    GrantSpec {
        rights: Rights::of(&[Ability::Read, Ability::Write]),
        target: GrantTarget::Scope(ORDERS),
    }
}

fn route<H: WorthWebhook>() -> WebhookRouteSpec {
    WebhookRouteSpec {
        provider: H::PROVIDER.into(),
        destination: H::DESTINATION,
        operation: H::OPERATION,
    }
}

/// The sync plugin `plugin_id`, signing with `key`: it serves the sync
/// jobs and relays the ERP's shipment events, both landing on `MAIN`.
pub fn erp_sync_manifest(plugin_id: &str, key: &HybridVerifyingKey) -> PluginManifestSpec {
    let on_main = [
        Ability::Enter,
        Ability::Commit,
        Ability::Read,
        Ability::Write,
    ];
    PluginManifestSpec {
        plugin_id: plugin_id.into(),
        verifying_key: key.clone(),
        purpose: ERP_SYNC,
        grants: vec![
            GrantSpec {
                rights: Rights::of(&on_main),
                target: GrantTarget::Branch(MAIN),
            },
            orders(),
        ],
        effects: vec![(
            SyncPurchaseOrderToErp::DESTINATION,
            SyncPurchaseOrderToErp::OPERATION,
        )],
        webhooks: vec![route::<ErpShipments>()],
        admission: PluginAdmission::Direct,
    }
}

/// The pricing plugin `plugin_id`, signing with `key`: it relays price
/// changes beyond tolerance, each landing on an intake of its own.
pub fn erp_pricing_manifest(plugin_id: &str, key: &HybridVerifyingKey) -> PluginManifestSpec {
    PluginManifestSpec {
        plugin_id: plugin_id.into(),
        verifying_key: key.clone(),
        purpose: ERP_PRICING,
        grants: vec![
            GrantSpec {
                rights: Rights::of(&[Ability::Enter, Ability::Read]),
                target: GrantTarget::Branch(MAIN),
            },
            orders(),
        ],
        effects: Vec::new(),
        webhooks: vec![route::<ErpPrices>()],
        admission: PluginAdmission::of(ErpPrices::ADMISSION),
    }
}
