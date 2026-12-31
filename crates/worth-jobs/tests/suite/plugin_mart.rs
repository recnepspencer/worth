//! The market plugins sync: what is due, the jobs that ask a plugin to sync
//! or ship it, and the ERP's status events.
use std::time::Duration;
use worth_query_host::SnapshotRead;

use worth_jobs::{
    admit_direct, AdmissionMode, AppendWebhook, Error, ExternalCursor, ExternalVersion,
    InboxDelivery, JobAuthority, JobDispatch, JobDispatcher, JobId, JobOptions, JobRun,
    OutOfOrderPolicy, PluginRecord, WebhookAdmitOutput, WebhookDelivery, WebhookInbox,
    WebhookReply, WorthJob, WorthWebhook,
};
use worth_query_decl::lowering::{Declares, Entity};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityId, EntityRef, EvidenceRef, PurposeId, RebacPolicy,
    ScopeKey, WorthBinaryValue, WorthEntity, WorthProgram, WorthQuery,
};
use worth_query_host::{Confined, Draft, HomeId};
use worth_query_open::HomeBuilder;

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

#[derive(WorthEntity)]
#[worth(name = "mart.order")]
pub struct Order {
    pub order: u64,
    pub seq: u64,
}

/// An order the market owes its customer, which a plugin is asked about.
#[derive(WorthEntity)]
#[worth(name = "mart.due")]
pub struct Due {
    pub order: u64,
}

/// What a plugin is told of an order that is due.
#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "mart.order_ref")]
pub struct OrderRef {
    pub order: u64,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "mart.ticketing", question = EntityRef<Due>, output = OrderRef, reads(Due::ORDER),
        memo(Due::ORDER))]
pub struct Ticketing;

impl Ticketing {
    fn evaluate<P>(
        r: &Confined<'_, P, Self>,
        due: &EntityRef<Due>,
    ) -> Result<
        OrderRef,
        worth_query_host::Demanded<<Self as worth_query_decl::lowering::WorthProducer>::Refusal>,
    >
    where
        P: worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Due>,
    {
        let due = *due;
        let order = r.field(due, Due::ORDER)?.present();
        let order = order.ok_or_else(|| worth_query_host::Error::not_found_entity(due.id()))?;
        Ok(OrderRef { order })
    }
}

/// An order a plugin synced or shipped, under the sequence it answered.
#[derive(WorthEntity)]
#[worth(name = "mart.filing", answers = Ticketing)]
pub struct Filing {
    pub due: EntityRef<Due>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Ticketing>,
    #[worth(answer = job)]
    pub seq: Option<u64>,
}

#[derive(WorthQuery)]
#[worth(name = "mart.filings", from = Filing, ability = Read, order_by(due))]
pub struct Filings;

/// `builder` with the market's check of a filing: every sequence will do.
pub fn checked<
    P: WorthProgram
        + Declares<Entity, Filing>
        + Declares<Entity, Due>
        + Declares<worth_query_decl::lowering::Producer, Ticketing>,
>(
    builder: HomeBuilder<P>,
) -> HomeBuilder<P> {
    builder
        .bind_recipe::<Ticketing>(Ticketing::evaluate)
        .bind_answer_check::<Filing>(|_, _, _, _| Ok(()))
}

/// `checked` plus the `JobDispatcher<Mart>` resource for opening a `Mart` home.
pub fn checked_mart(builder: HomeBuilder<Mart>) -> HomeBuilder<Mart> {
    checked(builder).provide_from(JobDispatcher::open)
}

#[derive(WorthEntity)]
#[worth(name = "mart.vault")]
pub struct Vault {
    pub owner: u64,
    #[worth(sensitive)]
    pub code: u64,
}

#[derive(WorthQuery)]
#[worth(name = "mart.orders", from = Order, ability = Read, order_by(seq))]
pub struct Orders;

#[worth_query_host::action(
    name = "mart.request_sync",
    subject = due,
    writes(Filing),
    effect = external,
    with = JobDispatcher<Mart>
)]
pub fn request_sync(
    d: &mut Draft<'_, Mart, RequestSync>,
    jobs: &JobDispatcher<Mart>,
    due: EntityRef<Due>,
    workload: [u8; 16],
    timeout_micros: u64,
    max_attempts: u32,
) -> Result<JobId, Error> {
    let asked = d.request_answer::<Filing>(due)?;
    let options = JobOptions {
        authority: JobAuthority::Workload(EntityId::from_le_bytes(workload)),
        timeout: Duration::from_micros(timeout_micros),
        max_attempts,
    };
    jobs.dispatch::<SyncOrder>(d, &asked, options)
}

#[worth_query_host::action(
    name = "mart.request_ship",
    subject = due,
    writes(Filing),
    effect = external,
    with = JobDispatcher<Mart>
)]
pub fn request_ship(
    d: &mut Draft<'_, Mart, RequestShip>,
    jobs: &JobDispatcher<Mart>,
    due: EntityRef<Due>,
    workload: [u8; 16],
    timeout_micros: u64,
    max_attempts: u32,
) -> Result<JobId, Error> {
    let asked = d.request_answer::<Filing>(due)?;
    let options = JobOptions {
        authority: JobAuthority::Workload(EntityId::from_le_bytes(workload)),
        timeout: Duration::from_micros(timeout_micros),
        max_attempts,
    };
    jobs.dispatch::<ShipOrder>(d, &asked, options)
}

/// Files a `Due` row in `SCOPE`.
#[worth_query_host::action(name = "mart.file_due", writes(Due))]
pub fn file_due(
    d: &mut Draft<'_, Mart, FileDue>,
    order: u64,
) -> Result<EntityRef<Due>, worth_query_host::Error> {
    d.in_scope(SCOPE).insert(Due { order })
}

/// A plugin's own session files an order.
#[worth_query_host::action(name = "mart.file_order", writes(Order))]
pub fn file_order(
    d: &mut Draft<'_, Mart, FileOrder>,
    order: u64,
    seq: u64,
) -> Result<(), worth_query_host::Error> {
    d.in_scope(SCOPE).insert(Order { order, seq })?;
    Ok(())
}

/// A plugin's own session files a vault row.
#[worth_query_host::action(name = "mart.file_vault", writes(Vault))]
pub fn file_vault(
    d: &mut Draft<'_, Mart, FileVault>,
    owner: u64,
    code: u64,
) -> Result<EntityRef<Vault>, worth_query_host::Error> {
    d.in_scope(VAULT).insert(Vault { owner, code })
}

/// An ERP status event lands as an `Order` row.
#[worth_query_host::action(
    name = "mart.status",
    writes(Order, WebhookInbox, ExternalCursor, WebhookReply)
)]
pub fn status(
    d: &mut Draft<'_, Mart, Status>,
    delivery: WebhookDelivery,
) -> Result<WebhookAdmitOutput, Error> {
    admit_direct::<ErpEvents>(d, delivery)
}

worth_program! {
    pub struct Mart;
    name: "mart",
    version: 1,
    resources: [JobDispatcher<Mart>],

    declare: [
        Order, Vault, Due, Filing,
        RequestSync, RequestShip, FileDue, FileOrder, FileVault, Status,
        AppendWebhook, JobRun, PluginRecord, WebhookInbox, ExternalCursor, WebhookReply,
        Orders, Filings, JobDispatch<SyncOrder>, JobDispatch<ShipOrder>,
        InboxDelivery<ErpEvents>, Ticketing,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "mart.order_seq")]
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
            type Answer = Filing;
        }
    };
}

kind!(SyncOrder, 0x4552_5001, ERP);
kind!(ShipOrder, 0x5348_5001, SHIPPING);

/// The ERP's status events, which its plugin relays signed.
pub struct ErpEvents;

impl WorthWebhook for ErpEvents {
    type Program = Mart;
    const PROVIDER: &'static str = "erp";
    const DESTINATION: u64 = 0x4552_5101;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = ERP;
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    const ORDER: OutOfOrderPolicy = OutOfOrderPolicy::IgnoreStale;
    type Event = OrderSeq;
    type Admit = Status;

    fn action(delivery: WebhookDelivery) -> Self::Admit {
        Status { delivery }
    }

    fn version(event: &OrderSeq) -> ExternalVersion {
        ExternalVersion {
            subject: event.order.to_le_bytes().to_vec(),
            seq: event.seq,
        }
    }

    fn admit(d: &mut Draft<'_, Mart, Status>, e: &OrderSeq) -> Result<(), Error> {
        d.in_scope(SCOPE).insert(Order {
            order: e.order,
            seq: e.seq,
        })?;
        Ok(())
    }
}
