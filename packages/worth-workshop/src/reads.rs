//! What a session reads of the desk: each order with its lines and total,
//! as that session's grants and purpose disclose them. A field withheld
//! from the reader reads as `None`, never as a guess.
use std::collections::BTreeMap;

use worth_query_decl::{EntityRef, Ref};
use worth_query_host::{Answer, ReadHead, Reads, Session, Standing};

use crate::desk::PurchaseDesk;
use crate::program::{
    order_ref, ErpSyncs, PoLine, PurchaseOrder, PurchaseOrders, Sku, Workshop, ERP_SYNCED,
};
use crate::Error;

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
        let order = order_ref(number)?;
        if !pinned.exists(order)? {
            return Ok(None);
        }
        read_order(&pinned, order, &acknowledged(&pinned)?).map(Some)
    }
}

/// Every order disclosed on this snapshot in number order.
pub fn read_orders(pinned: &ReadHead<Workshop>) -> Result<Vec<OrderView>, Error> {
    let synced = acknowledged(pinned)?;
    pinned
        .query_all(PurchaseOrders)?
        .rows()
        .iter()
        .map(|row| read_order(pinned, row.id()?, &synced))
        .collect()
}

/// The ERP's number for every order whose acknowledged sync still stands.
type Acknowledged = BTreeMap<EntityRef<PurchaseOrder>, u64>;

fn acknowledged(pinned: &ReadHead<Workshop>) -> Result<Acknowledged, Error> {
    let mut synced = Acknowledged::new();
    for sync in pinned.query_all(ErpSyncs)?.rows() {
        let sync = sync.id()?;
        if let Some(Standing::Current { value, .. }) = pinned.standing(sync)? {
            synced.insert(pinned.view(sync)?, value.erp_order);
        }
    }
    Ok(synced)
}

fn read_order(
    head: &ReadHead<Workshop>,
    order: Ref<PurchaseOrder>,
    synced: &Acknowledged,
) -> Result<OrderView, Error> {
    let mut page = head
        .read(OrderPage { order })
        .map_err(worth_query_host::Error::from)?;
    if let Some(&number) = synced.get(&order) {
        page.erp_status = ERP_SYNCED;
        page.erp_order = number;
    }
    Ok(page)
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

/// Order fields and ordered line projections. The desk adds any current ERP receipt.
#[worth_query_host::read(name = "workshop.order_page")]
pub fn order_page(r: &Reads, order: Ref<PurchaseOrder>) -> Answer<OrderView> {
    let po = r.at(order);
    let number = po.number()?;
    let mut lines = Vec::new();
    let mut total = 0_i128;
    for line in po.lines().order_by(PoLine::LINE).select::<LineFields>()? {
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
    Ok(OrderView {
        number,
        supplier: po.supplier()?.as_str().to_owned(),
        erp_status: po.erp_status()?,
        erp_order: 0,
        shipment: po.shipment()?,
        shipment_seq: po.shipment_seq()?,
        budget_cents: po.budget_cents().disclosed()?.present(),
        total_cents: i64::try_from(total).map_err(|_| {
            worth_query_host::Error::invariant_violation(
                "workshop.order_page",
                "order total exceeds the range of cents",
            )
        })?,
        lines,
    })
}
