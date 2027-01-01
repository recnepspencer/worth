//! What a session reads of the desk: each order with its lines and total,
//! as that session's grants and purpose disclose them. A field withheld
//! from the reader reads as `None`, never as a guess.
use crate::ErpSync;

use worth_query_decl::EntityRef;
use worth_query_host::{Answer, ReadHead, Reads, Session, Whole};

use crate::desk::PurchaseDesk;
use crate::program::{
    OrderTotal, PoLine, PurchaseOrder, PurchaseOrders, Sku, Workshop, ERP_SYNCED,
};
use crate::Error;

/// One order as a reader sees it.
// v2-guard: plain-data
#[derive(Clone, Debug, PartialEq, Eq, worth_query_decl::WorthBinaryValue)]
#[worth(name = "workshop.order_view")]
pub struct OrderView {
    pub number: u64,
    pub supplier: worth_query_decl::Label<64>,
    pub erp_status: u64,
    /// The ERP's own number for it; 0 until its sync is acknowledged.
    pub erp_order: u64,
    pub shipment: u64,
    pub shipment_seq: u64,
    /// `None` when the budget is withheld from the reader.
    pub budget_cents: Option<i64>,
    pub lines: Vec<LineView>,
    /// Complete only when the reader can price every line.
    pub total_cents: Whole<i64>,
}

/// One line as a reader sees it.
// v2-guard: plain-data
#[derive(Clone, Debug, PartialEq, Eq, worth_query_decl::WorthBinaryValue)]
#[worth(name = "workshop.line_view")]
pub struct LineView {
    pub line: u64,
    pub sku: Sku,
    pub quantity: i64,
    pub unit_price_cents: i64,
    pub approved_unit_price_cents: i64,
    pub line_total_cents: i64,
}

impl PurchaseDesk {
    /// Every order `reader` sees on its session's branch, in number order.
    pub fn orders(&self, reader: &Session<Workshop>) -> Result<Vec<OrderView>, Error> {
        read_orders(&reader.pin()?)
    }

    /// Order `number` as `reader` sees it, if it sees it at all.
    pub fn order(
        &self,
        reader: &Session<Workshop>,
        number: u64,
    ) -> Result<Option<OrderView>, Error> {
        let pinned = reader.pin()?;
        let order = PurchaseOrder::at(number)?;
        if !pinned.exists(order)? {
            return Ok(None);
        }
        Ok(Some(
            pinned
                .read(OrderPage { order })
                .map_err(worth_query_host::Error::from)?,
        ))
    }
}

/// Every order disclosed on this snapshot in number order.
pub fn read_orders(pinned: &ReadHead<Workshop>) -> Result<Vec<OrderView>, Error> {
    pinned
        .query_all(PurchaseOrders)?
        .rows()
        .iter()
        .map(|row| {
            Ok(pinned
                .read(OrderPage { order: row.id()? })
                .map_err(worth_query_host::Error::from)?)
        })
        .collect()
}

#[worth_query_decl::view(of=PoLine)]
struct LineFields {
    line: u64,
    sku: Sku,
    quantity: i64,
    unit_price_cents: i64,
    approved_unit_price_cents: i64,
    line_total_cents: i64,
}

/// Order fields and ordered line projections. Includes the current ERP receipt.
#[worth_query_host::read(program = Workshop, name = "workshop.order_page")]
pub fn order_page(r: &Reads, order: EntityRef<PurchaseOrder>) -> Answer<OrderView> {
    let po = r.at(order);
    let number = po.number()?;
    let mut lines = Vec::new();
    for line in po.lines().order_by(PoLine::LINE).select::<LineFields>()? {
        lines.push(LineView {
            line: line.line,
            sku: line.sku,
            quantity: line.quantity,
            unit_price_cents: line.unit_price_cents,
            approved_unit_price_cents: line.approved_unit_price_cents,
            line_total_cents: line.line_total_cents,
        });
    }
    let first = PoLine::at((number, 1)).map_err(worth_query_host::Error::from)?;
    let total_cents = r.fold::<OrderTotal>(first)?.try_map(|sum| {
        let (_, total) = sum
            .total()
            .ok_or(worth_query_host::Error::invariant_violation(
                "workshop.order_page",
                "order line count overflow",
            ))?;
        i64::try_from(total).map_err(|_| {
            worth_query_host::Error::invariant_violation(
                "workshop.order_page",
                "order total exceeds the range of cents",
            )
        })
    })?;
    let (erp_status, erp_order) = match po.current::<ErpSync>()? {
        Some(ack) => (ERP_SYNCED, ack.erp_order),
        None => (po.erp_status()?, 0),
    };
    Ok(OrderView {
        number,
        supplier: po.supplier()?,
        erp_status,
        erp_order,
        shipment: po.shipment()?,
        shipment_seq: po.shipment_seq()?,
        budget_cents: po.budget_cents().disclosed()?.present(),
        total_cents,
        lines,
    })
}

#[worth_query_host::read(program = Workshop, name = "workshop.required_budget")]
pub fn required_budget(
    r: &worth_query_host::Reads,
    order: worth_query_decl::EntityRef<PurchaseOrder>,
) -> worth_query_host::Answer<i64> {
    r.at(order).budget_cents()
}
