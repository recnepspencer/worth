//! The market plugins sync: orders, the jobs that sync and ship them,
//! and the ERP's status events.
use std::time::Duration;

use worth_jobs::{
    AdmissionMode, AppendWebhook, Error, ExternalCursor, ExternalVersion, InboxDelivery,
    JobDispatch, JobRun, OutOfOrderPolicy, PluginRecord, SettleJob, WebhookInbox, WebhookReply,
    WorthJob, WorthWebhook,
};
use worth_query_decl::{
    worth_program, BranchAuthorization, Declares, Effect, RebacPolicy, WorthAction,
    WorthBinaryValue, WorthQuery, WorthSchema,
};
use worth_query_host::{Draft, HomeId, PurposeId, ScopeKey};

pub const HOME: HomeId = HomeId::from_bytes([61; 16]);
pub const IDP: HomeId = HomeId::from_bytes([62; 16]);
pub const SCOPE: ScopeKey = ScopeKey::__from_raw_storage(9);
/// The market's catalog, which plugins only read.
pub const CATALOG: ScopeKey = ScopeKey::__from_raw_storage(10);
/// A vault whose codes are restricted fields.
pub const VAULT: ScopeKey = ScopeKey::__from_raw_storage(11);
pub const ERP: PurposeId = PurposeId::new(21);
pub const SHIPPING: PurposeId = PurposeId::new(22);
pub const LEASE: Duration = Duration::from_secs(60);
pub const ENDPOINT: &str = "https://idp.example/oauth/token";

#[derive(WorthSchema)]
#[worth(entity = "mart.order")]
pub struct Order {
    pub order: u64,
    pub seq: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "mart.vault")]
pub struct Vault {
    pub owner: u64,
    #[worth(sensitive)]
    pub code: u64,
}

#[derive(WorthQuery)]
#[worth(query = "mart.orders", from = Order, ability = Read, order_by(seq))]
pub struct Orders;

#[derive(WorthAction)]
#[worth(action = "mart.request", writes(JobRun), effect = external)]
pub struct Request {}

/// A synced or shipped order lands as an `Order` row.
#[derive(WorthAction)]
#[worth(action = "mart.sync", writes(Order, Vault, JobRun))]
pub struct Synced {}

/// An ERP status event lands as an `Order` row.
#[derive(WorthAction)]
#[worth(
    action = "mart.status",
    writes(Order, WebhookInbox, ExternalCursor, WebhookReply)
)]
pub struct Status {}

worth_program! {
    pub struct Mart;
    name: "mart",
    version: 1,
    entities: [Order, Vault],
    records: [JobRun, PluginRecord, WebhookInbox, ExternalCursor, WebhookReply],
    queries: [Orders],
    actions: [Request, Synced, Status, SettleJob, AppendWebhook],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(namespace = "mart.order_ref")]
pub struct OrderRef {
    pub order: u64,
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(namespace = "mart.order_seq")]
pub struct OrderSeq {
    pub order: u64,
    pub seq: u64,
}

macro_rules! kind {
    ($name:ident, $lane:literal, $purpose:ident) => {
        pub struct $name;
        impl WorthJob for $name {
            const DESTINATION: u64 = $lane;
            const OPERATION: u64 = 1;
            const PURPOSE: PurposeId = $purpose;
            const ADMISSION: AdmissionMode = AdmissionMode::Direct;
            type Input = OrderRef;
            type Output = OrderSeq;
            type Admit = Synced;
        }
        impl Declares<Effect, JobDispatch<$name>> for Mart {}
    };
}

kind!(SyncOrder, 0x4552_5001, ERP);
kind!(ShipOrder, 0x5348_5001, SHIPPING);

/// The ERP's status events, which its plugin relays signed.
pub struct ErpEvents;

impl WorthWebhook for ErpEvents {
    const PROVIDER: &'static str = "erp";
    const DESTINATION: u64 = 0x4552_5101;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = ERP;
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    const ORDER: OutOfOrderPolicy = OutOfOrderPolicy::IgnoreStale;
    type Event = OrderSeq;
    type Admit = Status;

    fn version(event: &OrderSeq) -> ExternalVersion {
        ExternalVersion {
            subject: event.order.to_le_bytes().to_vec(),
            seq: event.seq,
        }
    }
}

impl Declares<Effect, InboxDelivery<ErpEvents>> for Mart {}

pub fn land(d: &mut Draft<'_, Mart, Synced>, out: &OrderSeq) -> Result<(), Error> {
    d.in_scope(SCOPE).insert(Order {
        order: out.order,
        seq: out.seq,
    })?;
    Ok(())
}
