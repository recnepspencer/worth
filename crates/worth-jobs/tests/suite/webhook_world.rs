//! A shop whose payment provider posts signed webhooks: each verified
//! delivery lands in the durable inbox, and its admission records one
//! `Payment` row as the billing principal, in invoice sequence order. The
//! shop also sends signed shipment notices to a partner, whose replies
//! confirm them.
use std::error::Error as StdError;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use aws_lc_rs::hmac;
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use http::{HeaderMap, HeaderName, HeaderValue};
use worth_jobs::{
    admit_direct, admit_staged, AdmissionMode, AppendWebhook, Correlation, Error, ExternalCursor,
    ExternalVersion, HmacAlg, HmacVerifier, InboxDelivery, OutOfOrderPolicy, SealedSecret,
    WebhookAdmitOutput, WebhookConfig, WebhookDelivery, WebhookInbox, WebhookMount, WebhookReply,
    WebhookVerifier, WorthWebhook, WorthWebhookIngress,
};
use worth_query_decl::lowering::WorthEffect;
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityId, PurposeId, RebacPolicy, Rights,
    ScopeKey, Timestamp, WorthBinaryValue, WorthEntity, WorthQuery,
};
use worth_query_host::{Draft, Grant, GrantTarget, Home, HomeId, KmsScope, SnapshotRead, MAIN};
use worth_query_open::{CursorKey, HomeConfig, LocalKmsProvider, ManualClock, RamDisk, RamMedia};
use worth_query_ops::HomeWorker;
use worth_value::{MasterKey, SecretBinding, SecretEnvelope};

use super::outbound_webhook::{Notices, StagedReplies};
use super::staging_webhooks::Staged;
use super::webhook_admission::Mirror;

pub type Test<T = ()> = Result<T, Box<dyn StdError>>;

pub const HOME: HomeId = HomeId::from_bytes([51; 16]);
pub const SCOPE: ScopeKey = ScopeKey::__from_raw_storage(5);
pub const BILLING: PurposeId = PurposeId::new(11);
pub const PARTNER: PurposeId = PurposeId::new(12);
pub const START: i64 = 1_700_000_000_000_000;
pub const SECRET: &[u8] = b"whsec-current-0123456789";
pub const OLD_SECRET: &[u8] = b"whsec-previous-012345678";

#[derive(WorthEntity)]
#[worth(name = "shop.payment")]
pub struct Payment {
    pub invoice: u64,
    pub seq: u64,
    pub amount: u64,
}

#[derive(WorthQuery)]
#[worth(name = "shop.payments", from = Payment, ability = Read, order_by(seq))]
pub struct Payments;

/// Optional test hook resource invoked once before webhook admission commits.
#[derive(Clone, Default)]
pub struct ShopHook {
    pub before_admit: Arc<Mutex<Option<Box<dyn FnOnce() -> Result<(), Error> + Send>>>>,
}

impl ShopHook {
    pub fn set(&self, f: impl FnOnce() -> Result<(), Error> + Send + 'static) {
        if let Ok(mut guard) = self.before_admit.lock() {
            *guard = Some(Box::new(f));
        }
    }

    fn run_once(&self) -> Result<(), Error> {
        let next = self
            .before_admit
            .lock()
            .map_err(|_| Error::InvalidConfig)?
            .take();
        if let Some(f) = next {
            f()?;
        }
        Ok(())
    }
}

/// Admits a direct billing payment event: one `Payment` row.
#[worth_query_host::action(
    name = "shop.record_payment",
    writes(Payment, WebhookInbox, ExternalCursor, WebhookReply),
    with = ShopHook
)]
pub fn record_payment(
    d: &mut Draft<'_, Shop, RecordPayment>,
    hook: &ShopHook,
    delivery: WebhookDelivery,
) -> Result<WebhookAdmitOutput, Error> {
    hook.run_once()?;
    admit_direct::<Billing>(d, delivery)
}

/// Admits a mirror billing payment event with stale reconciliation.
#[worth_query_host::action(
    name = "shop.record_mirror",
    writes(Payment, WebhookInbox, ExternalCursor, WebhookReply)
)]
pub fn record_mirror(
    d: &mut Draft<'_, Shop, RecordMirror>,
    delivery: WebhookDelivery,
) -> Result<WebhookAdmitOutput, Error> {
    admit_direct::<Mirror>(d, delivery)
}

/// Admits a staged billing payment event on an intake branch.
#[worth_query_host::action(
    name = "shop.record_payment_staged",
    basis = reviewed,
    writes(Payment, WebhookInbox, ExternalCursor, WebhookReply),
    with = ShopHook
)]
pub fn stage_record_payment(
    d: &mut Draft<'_, Shop, StageRecordPayment>,
    hook: &ShopHook,
    delivery: WebhookDelivery,
) -> Result<WebhookAdmitOutput, Error> {
    hook.run_once()?;
    admit_staged::<Staged>(d, delivery)
}

/// Sends a shipment notice to the partner.
#[worth_query_host::action(name = "shop.send_notice", writes(Payment), effect = external)]
pub fn send_shipment_notice(
    d: &mut Draft<'_, Shop, SendShipmentNotice>,
    order: u64,
) -> Result<(), worth_query_host::Error> {
    d.send(&ShipmentNotice { order })?;
    Ok(())
}

/// Sends a partner acknowledgement.
#[worth_query_host::action(name = "shop.send_ack", writes(Payment), effect = external)]
pub fn send_partner_ack(
    d: &mut Draft<'_, Shop, SendPartnerAck>,
    effect: u64,
    event: [u8; 32],
) -> Result<(), worth_query_host::Error> {
    d.send(&PartnerAck { effect, event })?;
    Ok(())
}

/// Admits a partner's acknowledgement: no domain rows.
#[worth_query_host::action(
    name = "shop.acknowledge",
    writes(WebhookInbox, ExternalCursor, WebhookReply)
)]
pub fn acknowledge(
    d: &mut Draft<'_, Shop, Acknowledge>,
    delivery: WebhookDelivery,
) -> Result<WebhookAdmitOutput, Error> {
    admit_direct::<Partner>(d, delivery)
}

/// Admits a shipment notice at a partner home: no domain rows.
#[worth_query_host::action(
    name = "shop.acknowledge_notice",
    writes(WebhookInbox, ExternalCursor, WebhookReply)
)]
pub fn acknowledge_notice(
    d: &mut Draft<'_, Shop, AcknowledgeNotice>,
    delivery: WebhookDelivery,
) -> Result<WebhookAdmitOutput, Error> {
    admit_direct::<Notices>(d, delivery)
}

/// Admits a staged partner acknowledgement on an intake branch.
#[worth_query_host::action(
    name = "shop.acknowledge_staged",
    basis = reviewed,
    writes(WebhookInbox, ExternalCursor, WebhookReply)
)]
pub fn stage_acknowledge(
    d: &mut Draft<'_, Shop, StageAcknowledge>,
    delivery: WebhookDelivery,
) -> Result<WebhookAdmitOutput, Error> {
    admit_staged::<StagedReplies>(d, delivery)
}

worth_program! {
    pub struct Shop;
    name: "shop",
    version: 1,
    resources: [ShopHook],

    declare: [
        Payment, RecordPayment, RecordMirror, StageRecordPayment,
        SendShipmentNotice, SendPartnerAck,
        Acknowledge, AcknowledgeNotice, StageAcknowledge,
        AppendWebhook, WebhookInbox, ExternalCursor, WebhookReply,
        Payments, ShipmentNotice, PartnerAck,
        InboxDelivery<Billing>, InboxDelivery<Partner>, InboxDelivery<Mirror>,
        InboxDelivery<Notices>, InboxDelivery<Staged>, InboxDelivery<StagedReplies>,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "shop.invoice_paid")]
pub struct InvoicePaid {
    pub invoice: u64,
    pub seq: u64,
    pub amount: u64,
}

/// The payment provider: HMAC-signed, ordered per invoice.
pub struct Billing;

impl WorthWebhook for Billing {
    type Program = Shop;
    const PROVIDER: &'static str = "billing";
    const DESTINATION: u64 = 0x5745_4201;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = BILLING;
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    const ORDER: OutOfOrderPolicy = OutOfOrderPolicy::IgnoreStale;
    type Event = InvoicePaid;
    type Admit = RecordPayment;

    fn action(delivery: WebhookDelivery) -> Self::Admit {
        RecordPayment { delivery }
    }

    fn version(event: &InvoicePaid) -> ExternalVersion {
        ExternalVersion {
            subject: event.invoice.to_le_bytes().to_vec(),
            seq: event.seq,
        }
    }

    fn admit(d: &mut Draft<'_, Shop, RecordPayment>, event: &InvoicePaid) -> Result<(), Error> {
        record(d, event)
    }
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "shop.shipment_notice")]
pub struct ShipmentNotice {
    pub order: u64,
}

impl ::worth_query_decl::__macro::WorthDeclaration for ShipmentNotice {
    type Kind = ::worth_query_decl::lowering::Effect;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Effect(
            ::worth_query_decl::lowering::EffectDecl::of::<Self>(),
        );
}
impl WorthEffect for ShipmentNotice {
    const DESTINATION: u64 = 0x5348_0001;
    const OPERATION: u64 = 1;
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "shop.partner_ack")]
pub struct PartnerAck {
    pub effect: u64,
    pub event: [u8; 32],
}

/// The partner's replies: Worth-to-Worth, each answering one notice.
pub struct Partner;

impl WorthWebhook for Partner {
    type Program = Shop;
    const PROVIDER: &'static str = "partner";
    const DESTINATION: u64 = 0x5745_4202;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = PARTNER;
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    const ORDER: OutOfOrderPolicy = OutOfOrderPolicy::IgnoreStale;
    type Event = PartnerAck;
    type Admit = Acknowledge;

    fn action(delivery: WebhookDelivery) -> Self::Admit {
        Acknowledge { delivery }
    }

    fn version(event: &PartnerAck) -> ExternalVersion {
        ExternalVersion {
            subject: event.event.to_vec(),
            seq: 1,
        }
    }

    fn correlation(event: &PartnerAck) -> Option<Correlation> {
        Some(Correlation {
            effect: event.effect,
            event: event.event,
        })
    }

    fn admit(_: &mut Draft<'_, Shop, Acknowledge>, _: &PartnerAck) -> Result<(), Error> {
        Ok(())
    }
}

/// The billing admission: one payment row in the shop's scope.
pub fn record<A: worth_query_decl::lowering::Writes<Payment>>(
    d: &mut Draft<'_, Shop, A>,
    event: &InvoicePaid,
) -> Result<(), Error> {
    d.in_scope(SCOPE).insert(Payment {
        invoice: event.invoice,
        seq: event.seq,
        amount: event.amount,
    })?;
    Ok(())
}

#[derive(Clone, Copy, Debug)]
pub struct People {
    /// Admits billing events: `MAIN` and the shop's rows.
    pub billing: EntityId,
    /// Admits partner replies: `MAIN` only.
    pub partner: EntityId,
    pub reader: EntityId,
}

pub struct World {
    pub clock: Arc<ManualClock>,
    pub disk: RamDisk,
    pub home: Home<Shop>,
    pub ingress: WorthWebhookIngress<Shop>,
    pub people: People,
    pub kms: LocalKmsProvider,
    pub scope: KmsScope,
    pub hook: ShopHook,
}

pub fn config(id: HomeId, clock: &Arc<ManualClock>) -> HomeConfig {
    HomeConfig::new(id, clock.clone(), CursorKey::new([7; 32]))
}

pub fn binding<'a>(scope: &'a KmsScope, field: &'static str) -> SecretBinding<'a> {
    SecretBinding {
        home: HOME,
        entity: EntityId::from_le_bytes([0; 16]),
        aspect: "shop.webhook_secret",
        field,
        scope,
    }
}

impl World {
    pub fn new() -> Test<Self> {
        Self::at(HOME)
    }

    pub fn at(id: HomeId) -> Test<Self> {
        Self::crashing(id, worth_store::FaultPlan::none())
    }

    /// The shop `id`, whose storage crashes where `plan` says.
    pub fn crashing(id: HomeId, plan: worth_store::FaultPlan) -> Test<Self> {
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(START)));
        let disk = RamDisk::new();
        let media = RamMedia::with_faults(&disk, plan);
        let hook = ShopHook::default();
        let (home, _) = worth_query_open::HomeBuilder::<Shop>::new(media, config(id, &clock))
            .provide(hook.clone())
            .open()?;
        let people = enroll(&home)?;
        let ingress = WorthWebhookIngress::open(home.clone())?;
        let kms = LocalKmsProvider::from_master_key(MasterKey::hybrid([5; 32]));
        let scope = KmsScope::new("shop.webhooks")?;
        Ok(Self {
            clock,
            disk,
            home,
            ingress,
            people,
            kms,
            scope,
            hook,
        })
    }

    /// The shop after its home crashed and opened again.
    pub fn reopen(self) -> Test<Self> {
        let Self {
            clock,
            disk,
            home,
            ingress,
            people,
            kms,
            scope,
            hook,
        } = self;
        let id = home.home_id();
        drop((ingress, home));
        disk.crash();
        let (home, _) =
            worth_query_open::HomeBuilder::<Shop>::new(RamMedia::new(&disk), config(id, &clock))
                .provide(hook.clone())
                .open()?;
        let ingress = WorthWebhookIngress::open(home.clone())?;
        Ok(Self {
            clock,
            disk,
            home,
            ingress,
            people,
            kms,
            scope,
            hook,
        })
    }

    pub fn advance(&self, by: Duration) -> Test {
        Ok(self.clock.advance(by)?)
    }

    pub fn seconds(&self) -> Test<u64> {
        Ok(u64::try_from(self.home.clock()?.unix_micros() / 1_000_000)?)
    }

    /// An HMAC-SHA256 verifier of `current` and, rotating, `previous`.
    pub fn hmac(&self, current: &[u8], previous: Option<&[u8]>) -> Test<HmacVerifier> {
        let seal = |secret: &[u8], field| -> Test<SecretEnvelope> {
            Ok(HmacVerifier::seal(
                &self.kms,
                binding(&self.scope, field),
                secret,
            )?)
        };
        let current_env = seal(current, "current")?;
        let previous_env = previous.map(|p| seal(p, "previous")).transpose()?;
        let sealed = |field, envelope| SealedSecret {
            binding: binding(&self.scope, field),
            envelope,
        };
        Ok(HmacVerifier::open(
            HmacAlg::Sha256,
            &self.kms,
            sealed("current", &current_env),
            previous_env.as_ref().map(|e| sealed("previous", e)),
        )?)
    }

    /// The billing provider, verified by `verifier`, admitted as billing.
    pub fn billing<V: WebhookVerifier>(&self, verifier: V) -> Test<WebhookMount<Shop, Billing, V>> {
        let config = WebhookConfig::new(verifier, self.people.billing);
        Ok(self.ingress.mount(config)?)
    }

    pub fn worker<V: WebhookVerifier>(
        &self,
        mount: &WebhookMount<Shop, Billing, V>,
    ) -> Test<HomeWorker<'static, Shop>> {
        Ok(mount
            .serve(worth_query_ops::HomeWorkerBuilder::new(&self.home))
            .build()?)
    }

    /// The `(invoice, seq)` of every payment on `MAIN`.
    pub fn payments(&self) -> Test<Vec<(u64, u64)>> {
        let session = self.home.session(self.people.reader)?;
        let page = session.pin()?.query(Payments)?;
        page.rows()
            .iter()
            .map(|row| {
                let row = row.decode()?;
                Ok((row.invoice, row.seq))
            })
            .collect()
    }
}

fn enroll(home: &Home<Shop>) -> Test<People> {
    let branch = Rights::of(&[
        Ability::Enter,
        Ability::Commit,
        Ability::Read,
        Ability::Write,
    ]);
    let mut enrolled = Vec::new();
    for name in ["billing", "partner", "reader"] {
        let who = home.govern(|tx| tx.set_principal(name.as_bytes(), true))?.0;
        let label = format!("{name}@main");
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(label.as_bytes()),
                who,
                branch,
                GrantTarget::Branch(MAIN),
            ))
        })?;
        enrolled.push(who);
    }
    let [billing, partner, reader] = enrolled[..] else {
        return Err("three principals".into());
    };
    let scope = GrantTarget::Scope(SCOPE);
    let rows = Rights::of(&[Ability::Read, Ability::Write]);
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"billing"),
            billing,
            rows,
            scope,
        ))
    })?;
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"reader"),
            reader,
            Rights::of(&[Ability::Read]),
            scope,
        ))
    })?;
    Ok(People {
        billing,
        partner,
        reader,
    })
}

mod messages;
pub use messages::{headers, paid, signed};
