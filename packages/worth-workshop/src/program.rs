//! The desk's program: purchase orders keyed by [`OrderKey`] in
//! [`order_scope`], their lines keyed by [`LineKey`] in [`line_scope`], and
//! the installed actions that write them.
use worth_jobs::{
    admit_direct, admit_staged, AppendWebhook, ExternalCursor, InboxDelivery, JobAuthority,
    JobDispatch, JobDispatcher, JobId, JobOptions, JobRun, PluginRecord, WebhookAdmitOutput,
    WebhookDelivery, WebhookInbox, WebhookReply,
};
use worth_query_decl::{
    worth_program, BoundedString, BoundedVec, BranchAuthorization, EntityId, EntityRef, ExactSum,
    Label, Principal, PurposeId, RebacPolicy, ScopeKey, WorthBinaryValue, WorthEntity, WorthFold,
    WorthKey, WorthQuery, WorthRelation, WorthScalar,
};
use worth_query_host::{Draft, GrantTarget, RefusalKind};

use crate::erp::{
    AdmitAck, ErpHandoff, ErpPrices, ErpShipments, ErpSync, SyncPurchaseOrderToErp, SYNC_LEASE,
};
use crate::gate::{Main, PriceReview};
use crate::Error;

/// The scope every order is keyed in.
pub fn order_scope() -> ScopeKey {
    ScopeKey::named("workshop.orders")
}
/// The scope every order's lines are keyed in, apart from the orders, so
/// a grant to write an order's sync state writes no price.
pub fn line_scope() -> ScopeKey {
    ScopeKey::named("workshop.lines")
}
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

/// Typed key for [`PurchaseOrder`] rows in [`order_scope`].
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(name = "workshop.order_key", version = 1, life = owner)]
pub struct OrderKey(pub u64);

/// Typed key for [`PoLine`] rows in [`line_scope`].
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(name = "workshop.line_key", version = 1, life = owner)]
pub struct LineKey {
    pub number: u64,
    pub line: u64,
}

/// A purchase order. Its budget and internal note are sensitive: neither
/// plugin, nor anyone without `ReadSensitive` on the orders, reads them.
#[derive(WorthEntity)]
#[worth(name = "workshop.purchase_order", keyed = OrderKey)]
pub struct PurchaseOrder {
    pub number: u64,
    pub buyer: Principal,
    pub supplier: Label<64>,
    #[worth(written_by(SubmitOrder), initial = ERP_DRAFT)]
    pub erp_status: u64,
    #[worth(written_by(ShipmentUpdate), initial = SHIPMENT_NONE)]
    pub shipment: u64,
    #[worth(written_by(ShipmentUpdate), initial = 0)]
    pub shipment_seq: u64,
    #[worth(sensitive)]
    pub budget_cents: i64,
    #[worth(sensitive)]
    pub internal_note: Label<128>,
}

/// One line of an order. `approved_unit_price_cents` is the price its
/// buyer last stood behind: set when the buyer drafts the line, and from
/// then on only by [`AcceptPrice`]. `MAIN`'s gate lands no other price.
#[derive(WorthEntity)]
#[worth(name = "workshop.po_line", keyed = LineKey)]
pub struct PoLine {
    #[worth(fk(name = "workshop.line_of", cross_context, handle = LineOf))]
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

/// The draft fixes line order. An order reader may see the link even
/// when a line grant withholds its target.
#[derive(WorthRelation)]
#[worth(name="workshop.next_line", from=PoLine, to=PoLine, acyclic, cross_context)]
pub struct NextLine;

#[derive(WorthFold)]
#[worth(name="workshop.order_total", along=NextLine,
    node(PoLine::QUANTITY, PoLine::UNIT_PRICE_CENTS), summary=ExactSum<i64>,
    withheld_targets="an order cannot be priced from a partial list of lines")]
pub struct OrderTotal;
impl worth_query_ops::FoldLaw for OrderTotal {
    fn node(line: OrderTotalNode) -> ExactSum<i64> {
        // The required line_total_cents formula checks this product at commit.
        ExactSum::of(line.quantity * line.unit_price_cents)
    }
}

#[derive(WorthQuery)]
#[worth(name = "workshop.purchase_orders", from = PurchaseOrder, ability = Read, order_by(number))]
pub struct PurchaseOrders;

#[derive(WorthQuery)]
#[worth(name = "workshop.po_lines", from = PoLine, ability = Read, order_by(line))]
pub struct PoLines;

/// One drafted line input passed to [`DraftOrder`].
#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "workshop.draft_line")]
pub struct DraftLine {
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
            } if target == GrantTarget::Scope(order_scope()) => {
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
                target: GrantTarget::Scope(order_scope()),
            }),
        }
    }
}

/// The buyer drafts an order with its lines, each approved at the price
/// it is drafted at. Only a writer of [`line_scope`] inserts a line.
#[worth_query_host::action(name = "workshop.draft_order", writes(PurchaseOrder, PoLine, NextLine))]
pub fn draft_order(
    d: &mut Draft<'_, Workshop, DraftOrder>,
    number: u64,
    supplier: Label<64>,
    budget_cents: i64,
    internal_note: Label<128>,
    lines: BoundedVec<DraftLine, 64>,
) -> Result<(), Error> {
    let who = d.principal();
    let d = d.in_scope(order_scope());
    let po = d.insert_keyed(
        &order_key(number),
        NewPurchaseOrder {
            number,
            buyer: Principal::new(who)?,
            supplier,
            budget_cents,
            internal_note,
        }
        .build()?,
    )?;
    let mut previous = None;
    for (line, new) in (1_u64..).zip(lines.as_slice().iter().cloned()) {
        let current = d.in_scope(line_scope()).insert_keyed(
            &line_key(number, line),
            NewPoLine {
                po,
                number,
                line,
                sku: new.sku,
                quantity: new.quantity,
                unit_price_cents: new.unit_price_cents,
                approved_unit_price_cents: new.unit_price_cents,
            }
            .build()?,
        )?;
        if let Some(prior) = previous {
            d.in_scope(order_scope())
                .relate::<NextLine>(prior, current)?;
        }
        previous = Some(current);
    }
    Ok(())
}

/// The [`ErpSync`]s a reader may see, each for the order it is about.
#[derive(WorthQuery)]
#[worth(name = "workshop.erp_syncs", from = ErpSync, ability = Read, order_by(po))]
pub struct ErpSyncs;

/// The buyer submits an order: its status and its ERP sync, one commit.
#[worth_query_host::action(
    name = "workshop.submit_order",
    subject = order,
    writes(PurchaseOrder::ERP_STATUS, ErpSync),
    effect = external,
    with = JobDispatcher<Workshop>
)]
pub fn submit_order(
    d: &mut Draft<'_, Workshop, SubmitOrder>,
    dispatcher: &JobDispatcher<Workshop>,
    order: EntityRef<PurchaseOrder>,
    number: u64,
    authority: SubmitAuthority,
) -> Result<JobId, Error> {
    match d.read_field(order, PurchaseOrder::ERP_STATUS) {
        Ok(Some(ERP_DRAFT)) => {}
        Ok(Some(_)) => return Err(worth_jobs::Error::JobExists.into()),
        Ok(None) => return Err(Error::UnknownOrder(number)),
        Err(e) if e.kind() == RefusalKind::NotFound => return Err(Error::UnknownOrder(number)),
        Err(e) => return Err(e.into()),
    }
    d.set(order, PurchaseOrder::ERP_STATUS, ERP_SUBMITTED)?;
    let sync = d.request_answer::<ErpSync>(order)?;
    let options = JobOptions {
        authority: authority.to_job_authority()?,
        timeout: SYNC_LEASE,
        max_attempts: 3,
    };
    Ok(dispatcher.dispatch::<SyncPurchaseOrderToErp>(d, &sync, options)?)
}

/// A shipment event lands its state and sequence.
#[worth_query_host::action(
    name = "workshop.shipment",
    writes(
        PurchaseOrder::SHIPMENT,
        PurchaseOrder::SHIPMENT_SEQ,
        WebhookInbox,
        ExternalCursor,
        WebhookReply
    )
)]
pub fn shipment_update(
    d: &mut Draft<'_, Workshop, ShipmentUpdate>,
    delivery: WebhookDelivery,
) -> Result<WebhookAdmitOutput, worth_jobs::Error> {
    admit_direct::<ErpShipments>(d, delivery)
}

/// A supplier's new unit price, admitted on an intake branch only.
#[worth_query_host::action(
    name = "workshop.supplier_price",
    basis = reviewed,
    writes(PoLine::UNIT_PRICE_CENTS, WebhookInbox, ExternalCursor, WebhookReply)
)]
pub fn supplier_price(
    d: &mut Draft<'_, Workshop, SupplierPrice>,
    delivery: WebhookDelivery,
) -> Result<WebhookAdmitOutput, worth_jobs::Error> {
    admit_staged::<ErpPrices>(d, delivery)
}

/// The buyer stands behind a line's price: a WebAuthn step-up, spent once.
#[worth_query_host::action(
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
) -> Result<(), worth_query_host::Error> {
    d.set(line, PoLine::APPROVED_UNIT_PRICE_CENTS, price)
}

/// The buyer renegotiates a line's price directly on `MAIN`. It moves the
/// price only: `MAIN`'s gate lands it once [`AcceptPrice`] approved it.
#[worth_query_host::action(
    name = "workshop.revise_price",
    subject = line,
    writes(PoLine::UNIT_PRICE_CENTS)
)]
pub fn revise_price(
    d: &mut Draft<'_, Workshop, RevisePrice>,
    line: EntityRef<PoLine>,
    price: i64,
) -> Result<(), worth_query_host::Error> {
    d.set(line, PoLine::UNIT_PRICE_CENTS, price)
}

/// The buyer revises a line's quantity.
#[worth_query_host::action(
    name = "workshop.revise_quantity",
    subject = line,
    writes(PoLine::QUANTITY)
)]
pub fn revise_quantity(
    d: &mut Draft<'_, Workshop, ReviseQuantity>,
    line: EntityRef<PoLine>,
    quantity: i64,
) -> Result<(), worth_query_host::Error> {
    d.set(line, PoLine::QUANTITY, quantity)
}

worth_program! {
    pub struct Workshop;
    name: "workshop",
    version: 1,
    resources: [JobDispatcher<Workshop>],
    declare: [
        PurchaseOrder, PoLine, NextLine, OrderTotal, ErpSync,
        JobRun, PluginRecord, WebhookInbox, ExternalCursor, WebhookReply,
        PurchaseOrders, PoLines, ErpSyncs,
        DraftOrder, SubmitOrder, ShipmentUpdate, SupplierPrice, AcceptPrice, RevisePrice,
        ReviseQuantity,
        AppendWebhook,
        ErpHandoff, AdmitAck,
        Main, PriceReview,
        JobDispatch<SyncPurchaseOrderToErp>,
        InboxDelivery<ErpShipments>, InboxDelivery<ErpPrices>,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The typed key order `number` is stored under in [`order_scope`].
pub const fn order_key(number: u64) -> OrderKey {
    OrderKey(number)
}

/// The typed key line `line` of order `number` is stored under in [`line_scope`].
pub const fn line_key(number: u64, line: u64) -> LineKey {
    LineKey { number, line }
}

/// Order `number`, wherever it stands.
pub fn order_ref(number: u64) -> Result<EntityRef<PurchaseOrder>, worth_query_decl::Error> {
    EntityRef::keyed(order_scope(), &order_key(number))
}

/// Line `line` of order `number`.
pub fn line_ref(number: u64, line: u64) -> Result<EntityRef<PoLine>, worth_query_decl::Error> {
    EntityRef::keyed(line_scope(), &line_key(number, line))
}
