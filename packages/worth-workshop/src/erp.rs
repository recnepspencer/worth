//! The ERP integration's contract: the sync job a submitted order enqueues,
//! the ERP's shipment events, which land directly and monotonically on
//! `MAIN`, and its price changes beyond tolerance, which land only on
//! intake branches for the buyer's review. Each admission writes through
//! the fenced draft the platform hands it, never a session of its own.
use std::time::Duration;

use worth_jobs::{
    AdmissionMode, Error, ExternalVersion, InboxDelivery, JobDispatch, OutOfOrderPolicy,
    StagingPolicy, WorthJob, WorthWebhook,
};
use worth_query_decl::{Declares, Effect, WorthBinaryValue};
use worth_query_host::{Draft, PurposeId};

use crate::program::{
    line_ref, order_ref, ErpSynced, PoLine, PurchaseOrder, ShipmentUpdate, SupplierPrice, Workshop,
    ERP_PRICING, ERP_SYNC, ERP_SYNCED,
};

/// How long the ERP plugin holds one sync attempt.
pub const SYNC_LEASE: Duration = Duration::from_secs(60);

/// A price change of more than this many basis points goes to review.
pub const PRICE_TOLERANCE_BPS: i128 = 500;

/// Price changes wait on intakes under `intake/erp-price`, and land only
/// under an approval by someone other than their lander.
pub const PRICE_INTAKES: StagingPolicy = StagingPolicy {
    branch_prefix: "intake/erp-price",
    max_open_branches: 8,
    require_quorum: true,
};

/// The order a sync job carries.
#[derive(Clone, Debug, PartialEq, Eq, WorthBinaryValue)]
#[worth(namespace = "workshop.po_ref")]
pub struct PoRef {
    pub number: u64,
}

/// The ERP's acknowledgement of a sync: its own number for the order.
#[derive(Clone, Debug, PartialEq, Eq, WorthBinaryValue)]
#[worth(namespace = "workshop.erp_ack")]
pub struct ErpAck {
    pub number: u64,
    pub erp_order: u64,
}

/// The ERP's shipment state of an order, the `seq`th it reported.
#[derive(Clone, Debug, PartialEq, Eq, WorthBinaryValue)]
#[worth(namespace = "workshop.shipment_event")]
pub struct ShipmentEvent {
    pub number: u64,
    pub seq: u64,
    pub status: u64,
}

/// A supplier's new unit price for one line, the `seq`th it reported.
#[derive(Clone, Debug, PartialEq, Eq, WorthBinaryValue)]
#[worth(namespace = "workshop.price_event")]
pub struct PriceEvent {
    pub number: u64,
    pub line: u64,
    pub seq: u64,
    pub unit_price_cents: i64,
}

/// Syncs a submitted order to the ERP.
pub struct SyncPurchaseOrderToErp;

impl WorthJob for SyncPurchaseOrderToErp {
    const DESTINATION: u64 = 0x5750_4f01;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = ERP_SYNC;
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    type Input = PoRef;
    type Output = ErpAck;
    type Admit = ErpSynced;
}

impl Declares<Effect, JobDispatch<SyncPurchaseOrderToErp>> for Workshop {}

/// The ERP's shipment events, relayed signed by its sync plugin.
pub struct ErpShipments;

impl WorthWebhook for ErpShipments {
    const PROVIDER: &'static str = "erp";
    const DESTINATION: u64 = 0x5750_4f11;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = ERP_SYNC;
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    const ORDER: OutOfOrderPolicy = OutOfOrderPolicy::IgnoreStale;
    type Event = ShipmentEvent;
    type Admit = ShipmentUpdate;

    fn version(event: &ShipmentEvent) -> ExternalVersion {
        ExternalVersion {
            subject: event.number.to_be_bytes().to_vec(),
            seq: event.seq,
        }
    }
}

impl Declares<Effect, InboxDelivery<ErpShipments>> for Workshop {}

/// Price changes beyond tolerance, relayed signed by the pricing plugin.
pub struct ErpPrices;

impl WorthWebhook for ErpPrices {
    const PROVIDER: &'static str = "erp-price";
    const DESTINATION: u64 = 0x5750_4f21;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = ERP_PRICING;
    const ADMISSION: AdmissionMode = AdmissionMode::StagingBranch(PRICE_INTAKES);
    const ORDER: OutOfOrderPolicy = OutOfOrderPolicy::IgnoreStale;
    type Event = PriceEvent;
    type Admit = SupplierPrice;

    fn version(event: &PriceEvent) -> ExternalVersion {
        let subject = [event.number.to_be_bytes(), event.line.to_be_bytes()].concat();
        ExternalVersion {
            subject,
            seq: event.seq,
        }
    }
}

impl Declares<Effect, InboxDelivery<ErpPrices>> for Workshop {}

/// Lands a sync's acknowledgement on the order it names.
pub fn land_sync(d: &mut Draft<'_, Workshop, ErpSynced>, ack: &ErpAck) -> Result<(), Error> {
    let order = order_ref(ack.number);
    d.set(order, PurchaseOrder::ERP_STATUS, ERP_SYNCED)?;
    d.set(order, PurchaseOrder::ERP_ORDER, ack.erp_order)?;
    Ok(())
}

/// Lands a shipment event on the order it names. Its cursor, not this
/// draft, decides that it is the newest: a stale event never reaches here.
pub fn admit_shipment(
    d: &mut Draft<'_, Workshop, ShipmentUpdate>,
    event: &ShipmentEvent,
) -> Result<(), Error> {
    let order = order_ref(event.number);
    d.set(order, PurchaseOrder::SHIPMENT, event.status)?;
    d.set(order, PurchaseOrder::SHIPMENT_SEQ, event.seq)?;
    Ok(())
}

/// Lands a supplier's price on the line it names, on the intake its
/// delivery opened.
pub fn admit_price(
    d: &mut Draft<'_, Workshop, SupplierPrice>,
    event: &PriceEvent,
) -> Result<(), Error> {
    let line = line_ref(event.number, event.line);
    d.set(line, PoLine::UNIT_PRICE_CENTS, event.unit_price_cents)?;
    Ok(())
}

/// Whether a supplier's move from `approved` to `quoted` exceeds the
/// tolerance the supplier absorbs: more than 5% either way.
pub fn requires_buyer_review(approved: i64, quoted: i64) -> bool {
    let moved = (i128::from(quoted) - i128::from(approved)).abs();
    moved * 10_000 > i128::from(approved).abs() * PRICE_TOLERANCE_BPS
}
