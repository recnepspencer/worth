//! A purchase desk built on WORTH's public facades alone. Buyers sign in
//! with passkeys through the desk's identity provider, draft orders with
//! sensitive budgets and submit them: the submission and its
//! [`SyncPurchaseOrderToErp`] job commit together. A remote ERP plugin,
//! installed from a manifest its publisher signed, completes each sync
//! under a PQ-signed lease. The ERP's signed shipment events land on
//! `MAIN` directly and monotonically; a price change beyond 5% lands only
//! on an intake, which merges once the buyer has stood behind the price
//! with a WebAuthn step-up and approved the merge someone else lands.
//!
//! ```
//! use worth_workshop::{line_ref, order_ref, requires_buyer_review, PRICE_INTAKES};
//! // The supplier absorbs a move of 5% or less; anything more is reviewed.
//! assert!(!requires_buyer_review(10_000, 10_500));
//! assert!(!requires_buyer_review(10_000, 9_500));
//! assert!(requires_buyer_review(10_000, 10_501));
//! assert!(requires_buyer_review(10_000, 9_499));
//! // Orders and lines are keyed, so every door names the same row.
//! assert_eq!(order_ref(7)?, order_ref(7)?);
//! assert_ne!(line_ref(7, 1)?.id(), line_ref(7, 2)?.id());
//! // Reviewed prices land only under someone else's approval.
//! assert!(PRICE_INTAKES.require_quorum);
//! # Ok::<(), worth_query_decl::Error>(())
//! ```
#![forbid(unsafe_code)]

mod connector;
mod desk;
mod erp;
mod error;
mod front;
mod gate;
mod integration;
mod manifest;
mod price_landing;
mod program;
mod reads;

pub use connector::{access_token, ErpConnector};
pub use desk::{workshop_home, IdentityParts, NewLine, NewOrder, PurchaseDesk, StepUpIssuer};
pub use erp::{
    admit_price, admit_shipment, requires_buyer_review, ErpAck, ErpHandoff, ErpPrices,
    ErpShipments, ErpSync, PoRef, PriceEvent, ShipmentEvent, SyncPurchaseOrderToErp, SyncRefused,
    PRICE_INTAKES, PRICE_TOLERANCE_BPS, SYNC_LEASE,
};
pub use error::Error;
pub use front::{OrderPage, BUYER_ORDERS_PATH, ERP_ORDERS_PATH, PRICES_PATH, SHIPMENTS_PATH};
pub use gate::{ApprovedPrices, Main, PriceReview};
pub use integration::{PriceMount, ShipmentMount};
pub use manifest::{erp_pricing_manifest, erp_sync_manifest};
pub use program::{
    line_key, line_ref, line_scope, order_key, order_ref, order_scope, AcceptPrice, DraftLine,
    DraftOrder, ErpSyncs, LineKey, LineOf, NewPoLine, NewPurchaseOrder, NextLine, OrderKey,
    OrderTotal, PoLine, PoLines, PurchaseOrder, PurchaseOrders, RevisePrice, ReviseQuantity,
    ShipmentUpdate, Sku, SubmitAuthority, SubmitOrder, SupplierPrice, Workshop, ERP_DRAFT,
    ERP_PRICING, ERP_SUBMITTED, ERP_SYNC, ERP_SYNCED, SHIPMENT_CONFIRMED, SHIPMENT_DELIVERED,
    SHIPMENT_NONE, SHIPMENT_SHIPPED,
};
pub use reads::{read_orders, LineView, OrderView};
