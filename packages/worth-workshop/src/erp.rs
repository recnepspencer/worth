//! The ERP integration's contract: the sync a submitted order asks of the
//! ERP, answered by its acknowledgement and nothing else, the ERP's shipment
//! events, which land directly and monotonically on `MAIN`, and its price
//! changes beyond tolerance, which land only on intake branches for the
//! buyer's review. Each event writes through the fenced draft the platform
//! hands it, never a session of its own.
use std::time::Duration;

use worth_jobs::{Error, StagingPolicy};
use worth_query_decl::{EntityRef, ProducerRefusal, WorthBinaryValue};
use worth_query_host::{Demanded, Draft, Reads, Work};
use worth_query_open::{AnswerRejection, UploadedParts};

use crate::program::{PoLine, PurchaseOrder, Workshop, ERP_PRICING, ERP_SYNC};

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

/// The order a sync is about, and all its worker is told.
#[derive(Clone, Debug, PartialEq, Eq, WorthBinaryValue)]
#[worth(name = "workshop.po_ref")]
pub struct PoRef {
    pub number: u64,
}

/// The ERP's acknowledgement of a sync: its own number for the order.
#[derive(Clone, Debug, PartialEq, Eq, WorthBinaryValue)]
#[worth(name = "workshop.erp_ack")]
pub struct ErpAck {
    pub number: u64,
    pub erp_order: u64,
}

/// Why an acknowledgement is not the one a sync asked for.
#[derive(Clone, Debug, PartialEq, Eq, ProducerRefusal)]
#[worth(name = "workshop.sync_refusal")]
pub enum SyncRefused {
    #[worth(say = "order {acknowledged} was acknowledged, not order {asked}")]
    AnotherOrder { asked: u64, acknowledged: u64 },
}

/// Tells the ERP which order to take up. It reads the order's number alone,
/// so nothing that happens to the order meanwhile unsettles its sync.
#[worth_query_host::question(name = "workshop.erp_handoff", about=PurchaseOrder,
    answered_by=worker(row=ErpSync,name="workshop.erp_sync",field=po,value=ErpAck,
        job=SyncPurchaseOrderToErp,destination=0x5750_4f01,operation=1,purpose=ERP_SYNC),
    lease="60s",attempts=3)]
pub fn erp_handoff(
    reads: &Reads<'_, Workshop, ErpHandoff>,
    order: &EntityRef<PurchaseOrder>,
) -> Result<PoRef, Demanded<SyncRefused>> {
    let number = reads
        .at(*order)
        .number()
        .map_err(worth_query_host::Error::from)?;
    Ok(PoRef { number })
}

/// An acknowledgement answers for the order it was asked about alone.
#[worth_query_host::admit(for = ErpSync)]
pub fn admit_ack(
    asked: &PoRef,
    ack: &ErpAck,
    _: &UploadedParts<'_, ErpSync>,
    _: &Work,
) -> Result<(), AnswerRejection<SyncRefused>> {
    if ack.number != asked.number {
        return Err(AnswerRejection::refused(SyncRefused::AnotherOrder {
            asked: asked.number,
            acknowledged: ack.number,
        }));
    }
    Ok(())
}

/// The ERP's shipment state of an order, the `seq`th it reported.
#[derive(Clone, Debug, PartialEq, Eq, WorthBinaryValue)]
#[worth(name = "workshop.shipment_event")]
pub struct ShipmentEvent {
    pub number: u64,
    pub seq: u64,
    pub status: u64,
}

/// A supplier's new unit price for one line, the `seq`th it reported.
#[derive(Clone, Debug, PartialEq, Eq, WorthBinaryValue)]
#[worth(name = "workshop.price_event")]
pub struct PriceEvent {
    pub number: u64,
    pub line: u64,
    pub seq: u64,
    pub unit_price_cents: i64,
}

/// Whether a supplier's move from `approved` to `quoted` exceeds the
/// tolerance the supplier absorbs: more than 5% either way.
pub fn requires_buyer_review(approved: i64, quoted: i64) -> bool {
    let moved = (i128::from(quoted) - i128::from(approved)).abs();
    moved * 10_000 > i128::from(approved).abs() * PRICE_TOLERANCE_BPS
}

#[worth_query_decl::part()]
impl ErpActions {
    /// Lands a shipment event on the order it names. Its cursor, not this
    /// draft, decides that it is the newest: a stale event never reaches here.
    #[worth_query_host::action(as=ShipmentUpdate,name="workshop.shipment",
    webhook(as=ErpShipments, provider="erp",destination=0x5750_4f11,operation=1,purpose=ERP_SYNC),
    sequence(subject(number),seq=seq), writes(PurchaseOrder::SHIPMENT))]
    pub fn admit_shipment(
        d: &mut Draft<'_, Workshop, ShipmentUpdate>,
        event: &ShipmentEvent,
    ) -> Result<(), Error> {
        let order = PurchaseOrder::at(event.number).map_err(|_| Error::InvalidConfig)?;
        d.set(order, PurchaseOrder::SHIPMENT, event.status)?;
        Ok(())
    }

    /// Lands a supplier's price on the line it names, on the intake its
    /// delivery opened.
    #[worth_query_host::action(as=SupplierPrice,name="workshop.supplier_price",
    webhook(as=ErpPrices, provider="erp-price",destination=0x5750_4f21,operation=1,purpose=ERP_PRICING,staged=PRICE_INTAKES),
    sequence(subject(number,line),seq=seq), writes(PoLine::UNIT_PRICE_CENTS))]
    pub fn admit_price(
        d: &mut Draft<'_, Workshop, SupplierPrice>,
        event: &PriceEvent,
    ) -> Result<(), Error> {
        let line = PoLine::at((event.number, event.line)).map_err(|_| Error::InvalidConfig)?;
        d.set(line, PoLine::UNIT_PRICE_CENTS, event.unit_price_cents)?;
        Ok(())
    }
}
