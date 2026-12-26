//! What a session reads of the desk: each order with its lines and total,
//! as that session's grants and purpose disclose them. A field withheld
//! from the reader reads as `None`, never as a guess.
use worth_query_host::{PinnedSnapshot, Session};

use crate::desk::PurchaseDesk;
use crate::program::{order_ref, LineOf, PoLine, PurchaseOrderView, PurchaseOrders, Workshop};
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
        let pinned = reader.pin()?;
        match pinned.view(order_ref(number)) {
            Ok(row) => Ok(Some(read_order(&pinned, row)?)),
            Err(worth_query_host::Error::NotFound(_)) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }
}

/// Every order disclosed on this snapshot in number order.
pub fn read_orders(pinned: &PinnedSnapshot<Workshop>) -> Result<Vec<OrderView>, Error> {
    pinned
        .query_all(PurchaseOrders)?
        .iter()
        .map(|row| read_order(pinned, row.view()?))
        .collect()
}

fn read_order(
    pinned: &PinnedSnapshot<Workshop>,
    row: PurchaseOrderView,
) -> Result<OrderView, Error> {
    let mut lines = Vec::new();
    let mut total = 0_i128;
    for source in pinned
        .neighbors_in::<LineOf>(order_ref(row.number), usize::MAX)?
        .rows()
    {
        let line: PoLine = source.decode()?;
        total += i128::from(line.line_total_cents);
        lines.push(LineView {
            line: line.line,
            sku: line.sku.as_str().to_owned(),
            quantity: line.quantity,
            unit_price_cents: line.unit_price_cents,
            approved_unit_price_cents: line.approved_unit_price_cents,
            line_total_cents: line.line_total_cents,
        });
    }
    lines.sort_by_key(|line| line.line);
    Ok(OrderView {
        number: row.number,
        supplier: row.supplier.as_str().to_owned(),
        erp_status: row.erp_status,
        erp_order: row.erp_order,
        shipment: row.shipment,
        shipment_seq: row.shipment_seq,
        budget_cents: row.budget_cents.present(),
        total_cents: i64::try_from(total)
            .map_err(|_| Error::Wire("order total exceeds the range of cents"))?,
        lines,
    })
}
