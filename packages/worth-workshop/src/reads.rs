//! What a session reads of the desk: each order with its lines and total,
//! as that session's grants and purpose disclose them. A field withheld
//! from the reader reads as `None`, never as a guess.
use worth_query_host::{PinnedSnapshot, Session};

use crate::desk::PurchaseDesk;
use crate::program::{PoLine, PoLines, PurchaseOrder, PurchaseOrders, Workshop};
use crate::Error;

/// One order as a reader sees it.
// v2-guard: plain-data
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderView {
    pub number: u64,
    pub supplier: String,
    pub erp_status: u64,
    pub erp_order: u64,
    pub shipment: u64,
    pub shipment_seq: u64,
    /// `None` when the budget is withheld from the reader.
    pub budget_cents: Option<i64>,
    pub lines: Vec<LineView>,
    /// The sum of its lines' totals.
    pub total_cents: i64,
}

/// One line as a reader sees it.
// v2-guard: plain-data
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineView {
    pub line: u64,
    pub sku: String,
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
        Ok(self
            .orders(reader)?
            .into_iter()
            .find(|o| o.number == number))
    }
}

/// Every order `pinned` discloses, in number order: what a buyer's or a
/// plugin's snapshot shows of them.
pub fn read_orders(pinned: &PinnedSnapshot<Workshop>) -> Result<Vec<OrderView>, Error> {
    let mut lines = Vec::new();
    for row in pinned.query(PoLines)?.rows() {
        let row: PoLine = row.decode()?;
        lines.push((
            row.number,
            LineView {
                line: row.line,
                sku: row.sku.as_str().to_owned(),
                quantity: row.quantity,
                unit_price_cents: row.unit_price_cents,
                approved_unit_price_cents: row.approved_unit_price_cents,
                line_total_cents: row.line_total_cents,
            },
        ));
    }
    let mut orders = Vec::new();
    for row in pinned.query(PurchaseOrders)?.rows() {
        let number = row
            .value(PurchaseOrder::NUMBER)?
            .present()
            .unwrap_or_default();
        let supplier = row.value(PurchaseOrder::SUPPLIER)?.present();
        let mine: Vec<LineView> = lines
            .iter()
            .filter(|(n, _)| *n == number)
            .map(|(_, l)| l.clone())
            .collect();
        orders.push(OrderView {
            number,
            supplier: supplier.map(|s| s.as_str().to_owned()).unwrap_or_default(),
            erp_status: row
                .value(PurchaseOrder::ERP_STATUS)?
                .present()
                .unwrap_or_default(),
            erp_order: row
                .value(PurchaseOrder::ERP_ORDER)?
                .present()
                .unwrap_or_default(),
            shipment: row
                .value(PurchaseOrder::SHIPMENT)?
                .present()
                .unwrap_or_default(),
            shipment_seq: row
                .value(PurchaseOrder::SHIPMENT_SEQ)?
                .present()
                .unwrap_or_default(),
            budget_cents: row.value(PurchaseOrder::BUDGET_CENTS)?.present(),
            total_cents: mine.iter().map(|l| l.line_total_cents).sum(),
            lines: mine,
        });
    }
    Ok(orders)
}
