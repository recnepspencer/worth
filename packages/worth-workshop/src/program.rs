//! Orders and their lines occupy distinct declared disclosure scopes.
use worth::prelude::*;
use worth::worker::{
    AppendWebhook, ExternalCursor, InboxDelivery, JobAuthority, JobDispatch, JobDispatcher, JobId,
    JobRun, PluginRecord, WebhookInbox, WebhookReply,
};

use crate::erp::{
    AdmitAck, ErpActions, ErpHandoff, ErpPrices, ErpShipments, ErpSync, ShipmentUpdate,
    SyncPurchaseOrderToErp,
};
use crate::gate::{Main, PriceReview};
use crate::Error;

/// The purpose the ERP sync plugin's reads are bound to.
pub const ERP_SYNC: PurposeId = PurposeId::new(51);
/// The purpose the ERP pricing plugin's reads are bound to.
pub const ERP_PRICING: PurposeId = PurposeId::new(52);

/// An order the buyer is still drafting.
pub const ERP_DRAFT: u64 = 0;
/// Submitted: its sync to the ERP is asked for.
pub const ERP_SUBMITTED: u64 = 1;
/// The ERP acknowledged it under its own order number. No order stores it:
/// it is read off the order's [`ErpSync`].
pub const ERP_SYNCED: u64 = 2;

/// Shipment states, in the order an ERP reports them.
pub const SHIPMENT_NONE: u64 = 0;
pub const SHIPMENT_CONFIRMED: u64 = 1;
pub const SHIPMENT_SHIPPED: u64 = 2;
pub const SHIPMENT_DELIVERED: u64 = 3;

fn sku_rule(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Validated part SKU stored on purchase-order lines.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthScalar)]
#[worth(name = "workshop.sku", max = 32, check = sku_rule)]
pub struct Sku(BoundedString<32>);

/// A purchase order. Its budget and internal note are sensitive: neither
/// plugin, nor anyone without `ReadSensitive` on the orders, reads them.
#[entity(
    name = "workshop.purchase_order",
    key(number),
    placed_in = "workshop.orders"
)]
pub struct PurchaseOrder {
    pub number: u64,
    #[worth(written_by(DraftOrder), initial=actor)]
    pub buyer: Principal,
    pub supplier: Label<64>,
    #[worth(written_by(SubmitOrder), initial = ERP_DRAFT)]
    pub erp_status: u64,
    #[worth(written_by(ShipmentUpdate), initial = SHIPMENT_NONE)]
    pub shipment: u64,
    #[worth(sensitive)]
    pub budget_cents: i64,
    #[worth(sensitive)]
    pub internal_note: Label<128>,
}

/// One line of an order. `approved_unit_price_cents` is the price its
/// buyer last stood behind: set when the buyer drafts the line, and from
/// then on only by [`AcceptPrice`]. `MAIN`'s gate lands no other price.
#[entity(
    name = "workshop.po_line",
    key(number, line),
    placed_in = "workshop.lines",
    edits(set(quantity, unit_price_cents))
)]
pub struct PoLine {
    #[worth(fk(name = "workshop.line_of", cross_context, handle = LineOf, inverse = lines))]
    pub po: EntityRef<PurchaseOrder>,
    pub number: u64,
    pub line: u64,
    pub sku: Sku,
    pub quantity: i64,
    pub unit_price_cents: i64,
    #[worth(written_by(DraftOrder, AcceptPrice))]
    pub approved_unit_price_cents: i64,
    #[worth(derived = "quantity * unit_price_cents")]
    pub line_total_cents: i64,
}

/// The reduction covers every line linked to the order, including lines
/// outside the reader's grants. Only a whole group may be priced.
#[derive(WorthReduction)]
#[worth(name = "workshop.order_units", totals(PoLine::QUANTITY by po), summary = ExactSum<i64>)]
pub struct OrderUnits;

#[listing(name = "workshop.purchase_orders", from = PurchaseOrder, ability = Read, order_by(number))]
pub struct PurchaseOrders;

#[listing(name = "workshop.po_lines", from = PoLine, ability = Read, order_by(line))]
pub struct PoLines;

/// One drafted line input passed to [`DraftOrder`].
#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "workshop.draft_line")]
pub struct DraftLine {
    /// The source order's line number, which may have gaps.
    pub line: u64,
    pub sku: Sku,
    pub quantity: i64,
    pub unit_price_cents: i64,
}

/// Authority passed into [`SubmitOrder`] for dispatching [`SyncPurchaseOrderToErp`].
#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "workshop.submit_authority")]
#[repr(u8)]
pub enum SubmitAuthority {
    Workload { agent: EntityId } = 0,
    DelegatedOrderScope { agent: EntityId, grant: EntityId } = 1,
}

impl SubmitAuthority {
    pub fn from_job_authority(authority: JobAuthority) -> Result<Self, Error> {
        match authority {
            JobAuthority::Workload(agent) => Ok(Self::Workload { agent }),
            JobAuthority::Delegated {
                agent,
                grant,
                target,
            } if target == GrantTarget::Scope(PurchaseOrder::scope()) => {
                Ok(Self::DelegatedOrderScope { agent, grant })
            }
            JobAuthority::Delegated { .. } => Err(Error::Wire("unsupported delegation target")),
        }
    }

    pub fn to_job_authority(&self) -> Result<JobAuthority, Error> {
        match *self {
            Self::Workload { agent } => Ok(JobAuthority::Workload(agent)),
            Self::DelegatedOrderScope { agent, grant } => Ok(JobAuthority::Delegated {
                agent,
                grant,
                target: GrantTarget::Scope(PurchaseOrder::scope()),
            }),
        }
    }
}

/// The [`ErpSync`]s a reader may see, each for the order it is about.
#[listing(name = "workshop.erp_syncs", from = ErpSync, ability = Read, order_by(po))]
pub struct ErpSyncs;

#[part(
    entities(PurchaseOrder, PoLine, ErpSync),
    reductions(OrderUnits),
    queries(PurchaseOrders, PoLines, ErpSyncs),
    questions(
        ErpHandoff,
        AdmitAck,
        crate::reads::RequiredBudget,
        crate::reads::OrderPage
    ),
    branches(Main),
    policies(PriceReview)
)]
impl Orders {
    /// The buyer submits an order: its status and its ERP sync, one commit.
    #[action(
    name = "workshop.submit_order",
    subject = order,
    writes(PurchaseOrder::ERP_STATUS, ErpHandoff),
)]
    pub fn submit_order(
        d: &mut Draft<'_, Workshop, SubmitOrder>,
        order: EntityRef<PurchaseOrder>,
        number: u64,
        authority: SubmitAuthority,
    ) -> Result<JobId, Error> {
        match d.read_field(order, PurchaseOrder::ERP_STATUS) {
            Ok(Some(ERP_DRAFT)) => {}
            Ok(Some(_)) => return Err(worth::worker::Error::JobExists.into()),
            Ok(None) => return Err(Error::UnknownOrder(number)),
            Err(e) if e.kind() == RefusalKind::NotFound => return Err(Error::UnknownOrder(number)),
            Err(e) => return Err(e.into()),
        }
        d.set(order, PurchaseOrder::ERP_STATUS, ERP_SUBMITTED)?;
        let (_, job) = d.ask::<ErpHandoff>((order, authority.to_job_authority()?))?;
        Ok(job)
    }

    /// The buyer stands behind a line's price: a WebAuthn step-up, spent once.
    #[action(
    name = "workshop.accept_price",
    basis = reviewed,
    subject = line,
    writes(PoLine::APPROVED_UNIT_PRICE_CENTS),
    fresh_auth(max_age_secs = 300, single_use)
)]
    pub fn accept_price(
        d: &mut Draft<'_, Workshop, AcceptPrice>,
        line: EntityRef<PoLine>,
        price: i64,
    ) -> Result<(), worth::prelude::Error> {
        d.set(line, PoLine::APPROVED_UNIT_PRICE_CENTS, price)
    }

    /// The buyer revises a line's quantity.
    #[action(
    name = "workshop.revise_quantity",
    subject = line,
    writes(PoLine::QUANTITY)
)]
    pub fn revise_quantity(
        d: &mut Draft<'_, Workshop, ReviseQuantity>,
        line: EntityRef<PoLine>,
        quantity: i64,
    ) -> Result<(), worth::prelude::Error> {
        d.set(line, PoLine::QUANTITY, quantity)
    }

    /// The buyer drafts an order with its lines, each approved at the price
    /// it is drafted at. Only a writer of [`PoLine::scope`] inserts a line.
    #[action(name = "workshop.draft_order", writes(PurchaseOrder, PoLine))]
    pub fn draft_order(
        d: &mut Draft<'_, Orders, DraftOrder>,
        number: u64,
        supplier: Label<64>,
        budget_cents: i64,
        internal_note: Label<128>,
        lines: BoundedVec<DraftLine, 64>,
    ) -> Result<(), Error> {
        let po = d.insert(NewPurchaseOrder {
            number,
            supplier,
            budget_cents,
            internal_note,
        })?;

        for new in lines.as_slice().iter().cloned() {
            d.insert(NewPoLine {
                po,
                number,
                line: new.line,
                sku: new.sku,
                quantity: new.quantity,
                unit_price_cents: new.unit_price_cents,
                approved_unit_price_cents: new.unit_price_cents,
            })?;
        }
        Ok(())
    }
}

program! {
    pub struct Workshop;
    name: "workshop",
    version: 1,
    resources: [JobDispatcher<Workshop>],
    parts:[Orders, ErpActions],
    records:[JobRun, PluginRecord, WebhookInbox, ExternalCursor, WebhookReply],
    actions:[AppendWebhook],
    effects:[JobDispatch<SyncPurchaseOrderToErp>, InboxDelivery<ErpShipments>, InboxDelivery<ErpPrices>],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    expose Desk at "/desk" {
        read PurchaseOrders => "purchase-orders",
        read PoLines => "lines",
        act AcceptPrice => "lines/{line}/accept-price",
        act ReviseQuantity => "lines/{line}/quantity",
    }
    expose Erp at "/erp" {
        read PurchaseOrders => "purchase-orders",
    }
}
