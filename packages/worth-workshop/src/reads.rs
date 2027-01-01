//! What a session reads of the desk: each order with its lines and total,
//! as that session's grants and purpose disclose them. A field withheld
//! from the reader reads as `None`, never as a guess.
use std::collections::BTreeMap;

use worth_query_decl::EntityRef;
use worth_query_host::{PinnedSnapshot, Reduced, Session, SnapshotRead, Standing};

use crate::desk::PurchaseDesk;
use crate::program::{
    line_ref, order_ref, ErpSyncs, LineOf, OrderTotal, PoLine, PurchaseOrder, PurchaseOrderView,
    PurchaseOrders, Workshop, ERP_SYNCED,
};
use crate::Error;
use worth_query_ops::PinnedSnapshotOpsExt;

/// One order as a reader sees it.
// v2-guard: plain-data
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderView {
    pub number: u64,
    pub supplier: String,
    pub erp_status: u64,
    /// The ERP's own number for it; 0 until its sync is acknowledged.
    pub erp_order: u64,
    pub shipment: u64,
    pub shipment_seq: u64,
    /// `None` when the budget is withheld from the reader.
    pub budget_cents: Option<i64>,
    pub lines: Vec<LineView>,
    /// Complete only when the reader can price every line.
    pub total_cents: Reduced<i64>,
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
        pinned
            .get_view(order_ref(number)?)?
            .map(|row| read_order(&pinned, row, &acknowledged(&pinned)?))
            .transpose()
    }
}

/// Every order disclosed on this snapshot in number order.
pub fn read_orders(pinned: &PinnedSnapshot<Workshop>) -> Result<Vec<OrderView>, Error> {
    let synced = acknowledged(pinned)?;
    pinned
        .query_with(PurchaseOrders, worth_query_host::QueryOptions::All)?
        .rows()
        .iter()
        .map(|row| read_order(pinned, row.view()?, &synced))
        .collect()
}

/// The ERP's number for every order whose acknowledged sync still stands.
type Acknowledged = BTreeMap<EntityRef<PurchaseOrder>, u64>;

fn acknowledged(pinned: &PinnedSnapshot<Workshop>) -> Result<Acknowledged, Error> {
    let mut synced = Acknowledged::new();
    for sync in pinned
        .query_with(ErpSyncs, worth_query_host::QueryOptions::All)?
        .rows()
    {
        let sync = sync.id()?;
        if let Some(Standing::Current { value, .. }) = pinned.standing(sync)? {
            synced.insert(pinned.view(sync)?, value.erp_order);
        }
    }
    Ok(synced)
}

fn read_order(
    pinned: &PinnedSnapshot<Workshop>,
    row: PurchaseOrderView,
    synced: &Acknowledged,
) -> Result<OrderView, Error> {
    let mut lines = Vec::new();
    let order = order_ref(row.number)?;
    for source in pinned.neighbors_in::<LineOf>(order, usize::MAX)?.rows() {
        let line: PoLine = source.decode()?;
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
    let first = line_ref(row.number, 1)?;
    let total_cents = match pinned.with_job(|job| job.fold::<OrderTotal>(first))? {
        Reduced::Undisclosed => Reduced::Undisclosed,
        Reduced::Complete(sum) => {
            let (_, total) = sum
                .total()
                .ok_or(Error::Wire("order line count overflow"))?;
            Reduced::Complete(
                i64::try_from(total)
                    .map_err(|_| Error::Wire("order total exceeds the range of cents"))?,
            )
        }
    };
    let erp_order = synced.get(&order).copied();
    Ok(OrderView {
        number: row.number,
        supplier: row.supplier.as_str().to_owned(),
        erp_status: erp_order.map_or(row.erp_status, |_| ERP_SYNCED),
        erp_order: erp_order.unwrap_or(0),
        shipment: row.shipment,
        shipment_seq: row.shipment_seq,
        budget_cents: row.budget_cents.present(),
        total_cents,
        lines,
    })
}
