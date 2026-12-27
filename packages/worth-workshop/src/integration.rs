//! How the desk's ERP plugins work in it: the sync plugin is handed the
//! leases of submitted orders and owns the shipment provider; the pricing
//! plugin owns the price provider. Each mount admits as its plugin's own
//! principal through the platform's fenced doors, so a suspended plugin's
//! work stops at the next commit whatever it still holds.
use worth_jobs::{
    HybridWebhookVerifier, InstalledPlugin, JobCompletions, LeasedJob, PluginHost,
    WebhookAdmission, WebhookConfig, WebhookMount,
};
use worth_query_host::{Approval, BranchId, HomeWorkerBuilder, MergeReview, Receipt, Session};
use worth_sso::HybridVerifyingKey;

use crate::desk::PurchaseDesk;
use crate::erp::{
    admit_price, admit_shipment, land_sync, ErpPrices, ErpShipments, SyncPurchaseOrderToErp,
    PRICE_INTAKES,
};
use crate::program::Workshop;
use crate::Error;

/// The shipment provider, verified under the sync plugin's own key.
pub type ShipmentMount = WebhookMount<Workshop, ErpShipments, HybridWebhookVerifier>;
/// The price provider, verified under the pricing plugin's own key.
pub type PriceMount = WebhookMount<Workshop, ErpPrices, HybridWebhookVerifier>;

impl PurchaseDesk {
    /// Serves the sync jobs to `plugin` on `worker`: `deliver` hands each
    /// PQ-signed lease to the plugin, which completes it at
    /// [`COMPLETE_PATH`](worth_jobs::COMPLETE_PATH). The jobs' ledger, not
    /// `deliver`, holds the work: a lease lost on the way expires and is
    /// handed out again.
    pub fn serve_sync<'a>(
        &self,
        plugin: &InstalledPlugin,
        worker: HomeWorkerBuilder<'a, Workshop>,
        deliver: impl Fn(LeasedJob<SyncPurchaseOrderToErp>) -> Result<(), worth_jobs::Error>
            + Send
            + Sync
            + 'static,
    ) -> Result<HomeWorkerBuilder<'a, Workshop>, Error> {
        let id = plugin.plugin_id();
        Ok(PluginHost::serve_jobs::<Workshop, SyncPurchaseOrderToErp>(
            self.jobs(),
            id,
            worker,
            deliver,
        )?)
    }

    /// The completion route's admissions: a sync lands its ERP order.
    pub fn completions(&self) -> Result<JobCompletions<Workshop>, Error> {
        Ok(self
            .jobs()
            .completions()
            .kind::<SyncPurchaseOrderToErp>(|d, o, _| land_sync(d, o))?)
    }

    /// The shipment provider `plugin` owns, verified under `key`.
    pub fn mount_shipments(
        &self,
        plugin: &InstalledPlugin,
        key: &HybridVerifyingKey,
    ) -> Result<ShipmentMount, Error> {
        let config =
            WebhookConfig::new(HybridWebhookVerifier::new(key.clone()), plugin.principal());
        let admission = WebhookAdmission::new(admit_shipment);
        Ok(PluginHost::mount_webhook(
            self.ingress(),
            plugin.plugin_id(),
            config,
            admission,
        )?)
    }

    /// The price provider `plugin` owns, verified under `key`.
    pub fn mount_prices(
        &self,
        plugin: &InstalledPlugin,
        key: &HybridVerifyingKey,
    ) -> Result<PriceMount, Error> {
        let config =
            WebhookConfig::new(HybridWebhookVerifier::new(key.clone()), plugin.principal());
        let admission = WebhookAdmission::new(admit_price);
        Ok(PluginHost::mount_webhook(
            self.ingress(),
            plugin.plugin_id(),
            config,
            admission,
        )?)
    }

    /// The price intakes awaiting review.
    pub fn price_intakes(&self) -> Result<Vec<BranchId>, Error> {
        let open = self.ingress().intakes().open_intakes(PRICE_INTAKES)?;
        Ok(open.into_iter().map(|(_, branch)| branch).collect())
    }

    /// What landing `intake` on `MAIN` would change and where it conflicts,
    /// as `reviewer` may see it.
    pub fn review(
        &self,
        reviewer: &Session<Workshop>,
        intake: BranchId,
    ) -> Result<MergeReview<Workshop>, Error> {
        Ok(self
            .ingress()
            .intakes()
            .preview_land(reviewer, intake, None)?)
    }

    /// `approver`'s approval of landing `intake` exactly as `review` showed.
    pub fn approve(
        &self,
        approver: &Session<Workshop>,
        review: &MergeReview<Workshop>,
    ) -> Result<Approval, Error> {
        Ok(approver.branches().approve(review.proposal())?)
    }

    /// `lander` lands `intake` on `MAIN` under `approval`; the intake is
    /// retired with it.
    pub fn land(
        &self,
        lander: &Session<Workshop>,
        intake: BranchId,
        approval: Option<&Approval>,
    ) -> Result<Receipt, Error> {
        let plan = (intake, None);
        Ok(self
            .ingress()
            .intakes()
            .land(PRICE_INTAKES, lander, plan, approval)?)
    }

    /// `reviewer` rejects `intake`: it is retired and lands nothing.
    pub fn reject(&self, reviewer: &Session<Workshop>, intake: BranchId) -> Result<(), Error> {
        Ok(self
            .ingress()
            .intakes()
            .reject(PRICE_INTAKES, reviewer, intake)?)
    }
}
