//! The desk's program: purchase orders keyed by their number in
//! [`order_scope`], their lines keyed by order and line in [`line_scope`], and the
//! actions that write them. Each ERP admission declares only the fields it
//! may write, and each plugin's grants open only the scope it works in: the
//! sync plugin writes orders and only reads lines, the pricing plugin
//! writes lines and only reads orders.
use worth_jobs::{
    AppendWebhook, ExternalCursor, InboxDelivery, JobDispatch, JobRun, PluginRecord, WebhookInbox,
    WebhookReply,
};
use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityRef, Label, Principal, PurposeId,
    RebacPolicy, ScopeKey, WorthAction, WorthEntity, WorthQuery, WorthScalar,
};

use crate::erp::{AdmitAck, ErpHandoff, ErpPrices, ErpShipments, ErpSync, SyncPurchaseOrderToErp};
use crate::gate::{Main, PriceReview};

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

/// A purchase order. Its budget and internal note are sensitive: neither
/// plugin, nor anyone without `ReadSensitive` on the orders, reads them.
#[derive(WorthEntity)]
#[worth(name = "workshop.purchase_order")]
pub struct PurchaseOrder {
    pub number: u64,
    pub buyer: Principal,
    pub supplier: Label<64>,
    pub erp_status: u64,
    pub shipment: u64,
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
#[worth(name = "workshop.po_line")]
pub struct PoLine {
    #[worth(fk(name = "workshop.line_of", cross_context, handle = LineOf))]
    pub po: EntityRef<PurchaseOrder>,
    pub number: u64,
    pub line: u64,
    pub sku: Sku,
    pub quantity: i64,
    pub unit_price_cents: i64,
    pub approved_unit_price_cents: i64,
    #[worth(derived = "quantity * unit_price_cents")]
    pub line_total_cents: i64,
}

#[derive(WorthQuery)]
#[worth(name = "workshop.purchase_orders", from = PurchaseOrder, ability = Read, order_by(number))]
pub struct PurchaseOrders;

#[derive(WorthQuery)]
#[worth(name = "workshop.po_lines", from = PoLine, ability = Read, order_by(line))]
pub struct PoLines;

/// The buyer drafts an order with its lines, each approved at the price
/// it is drafted at. Only a writer of [`line_scope`] inserts a line.
#[derive(WorthAction)]
#[worth(name = "workshop.draft_order", writes(PurchaseOrder, PoLine))]
pub struct DraftOrder {}

/// The [`ErpSync`]s a reader may see, each for the order it is about.
#[derive(WorthQuery)]
#[worth(name = "workshop.erp_syncs", from = ErpSync, ability = Read, order_by(po))]
pub struct ErpSyncs;

/// The buyer submits an order: its status and its ERP sync, one commit.
#[derive(WorthAction)]
#[worth(
    name = "workshop.submit_order",
    writes(PurchaseOrder::ERP_STATUS, ErpSync, JobRun),
    effect = external
)]
pub struct SubmitOrder {}

/// A shipment event lands its state and sequence.
#[derive(WorthAction)]
#[worth(
    name = "workshop.shipment",
    writes(
        PurchaseOrder::SHIPMENT,
        PurchaseOrder::SHIPMENT_SEQ,
        WebhookInbox,
        ExternalCursor,
        WebhookReply
    )
)]
pub struct ShipmentUpdate {}

/// A supplier's new unit price, admitted on an intake branch only.
#[derive(WorthAction)]
#[worth(
    name = "workshop.supplier_price", basis = reviewed,
    writes(PoLine::UNIT_PRICE_CENTS, WebhookInbox, ExternalCursor, WebhookReply)
)]
pub struct SupplierPrice {}

/// The buyer stands behind a line's price: a WebAuthn step-up, spent once.
#[derive(WorthAction)]
#[worth(
    name = "workshop.accept_price", basis = reviewed,
    writes(PoLine::APPROVED_UNIT_PRICE_CENTS),
    fresh_auth(max_age_secs = 300, single_use)
)]
pub struct AcceptPrice {
    pub price: i64,
}

impl AcceptPrice {
    /// The line is the action subject. Encode the only other input, the
    /// signed price in cents, as eight big-endian bytes with zero padding.
    pub fn request(&self) -> [u8; 32] {
        let mut request = [0; 32];
        let (price, _) = request.split_at_mut(8);
        price.copy_from_slice(&self.price.to_be_bytes());
        request
    }
}

/// The buyer renegotiates a line's price directly on `MAIN`. It moves the
/// price only: `MAIN`'s gate lands it once [`AcceptPrice`] approved it.
#[derive(WorthAction)]
#[worth(name = "workshop.revise_price", writes(PoLine::UNIT_PRICE_CENTS))]
pub struct RevisePrice {}

worth_program! {
    pub struct Workshop;
    name: "workshop",
    version: 1,
    declare: [
        PurchaseOrder, PoLine, ErpSync,
        JobRun, PluginRecord, WebhookInbox, ExternalCursor, WebhookReply,
        PurchaseOrders, PoLines, ErpSyncs,
        DraftOrder, SubmitOrder, ShipmentUpdate, SupplierPrice, AcceptPrice, RevisePrice,
        AppendWebhook,
        ErpHandoff, AdmitAck,
        Main, PriceReview,
        JobDispatch<SyncPurchaseOrderToErp>,
        InboxDelivery<ErpShipments>, InboxDelivery<ErpPrices>,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The key order `number` is stored under in [`order_scope`].
pub fn order_key(number: u64) -> [u8; 8] {
    number.to_be_bytes()
}

/// The key line `line` of order `number` is stored under in [`line_scope`].
pub fn line_key(number: u64, line: u64) -> [u8; 16] {
    let mut key = [0; 16];
    let (head, tail) = key.split_at_mut(8);
    head.copy_from_slice(&number.to_be_bytes());
    tail.copy_from_slice(&line.to_be_bytes());
    key
}

/// Order `number`, wherever it stands.
pub fn order_ref(number: u64) -> EntityRef<PurchaseOrder> {
    EntityRef::keyed(order_scope(), &order_key(number))
}

/// Line `line` of order `number`.
pub fn line_ref(number: u64, line: u64) -> EntityRef<PoLine> {
    EntityRef::keyed(line_scope(), &line_key(number, line))
}
