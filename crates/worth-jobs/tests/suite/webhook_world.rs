//! A shop whose payment provider posts signed webhooks: each verified
//! delivery lands in the durable inbox, and its admission records one
//! `Payment` row as the billing principal, in invoice sequence order. The
//! shop also sends signed shipment notices to a partner, whose replies
//! confirm them.
use std::error::Error as StdError;
use std::sync::Arc;
use std::time::Duration;

use aws_lc_rs::hmac;
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use http::{HeaderMap, HeaderName, HeaderValue};
use worth_jobs::{
    AdmissionMode, AppendWebhook, Correlation, Error, ExternalCursor, ExternalVersion, HmacAlg,
    HmacVerifier, InboxDelivery, OutOfOrderPolicy, SealedSecret, WebhookAdmission, WebhookConfig,
    WebhookInbox, WebhookMount, WebhookReply, WebhookVerifier, WorthWebhook, WorthWebhookIngress,
};
use worth_query_decl::WorthEffect;
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityId, PurposeId, RebacPolicy, Rights,
    ScopeKey, Timestamp, WorthAction, WorthBinaryValue, WorthQuery, WorthSchema,
};
use worth_query_host::{
    CursorKey, Draft, Grant, GrantTarget, Home, HomeConfig, HomeId, HomeWorker, KmsScope,
    LocalKmsProvider, ManualClock, RamDisk, RamMedia, SnapshotRead, MAIN,
};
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

#[derive(WorthSchema)]
#[worth(entity = "shop.payment")]
pub struct Payment {
    pub invoice: u64,
    pub seq: u64,
    pub amount: u64,
}

#[derive(WorthQuery)]
#[worth(query = "shop.payments", from = Payment, ability = Read, order_by(seq))]
pub struct Payments;

/// Admits a payment event: one `Payment` row.
#[derive(WorthAction)]
#[worth(
    action = "shop.record_payment",
    writes(Payment, WebhookInbox, ExternalCursor, WebhookReply)
)]
pub struct RecordPayment {}

#[derive(WorthAction)]
#[worth(
    action = "shop.record_payment_staged", basis = reviewed,
    writes(Payment, WebhookInbox, ExternalCursor, WebhookReply)
)]
pub struct StageRecordPayment {}

/// Sends a shipment notice to the partner; it writes no row itself.
#[derive(WorthAction)]
#[worth(action = "shop.notify", writes(Payment), effect = external)]
pub struct Notify {}

/// Admits a partner's acknowledgement: no domain rows.
#[derive(WorthAction)]
#[worth(
    action = "shop.acknowledge",
    writes(WebhookInbox, ExternalCursor, WebhookReply)
)]
pub struct Acknowledge {}

#[derive(WorthAction)]
#[worth(
    action = "shop.acknowledge_staged", basis = reviewed,
    writes(WebhookInbox, ExternalCursor, WebhookReply)
)]
pub struct StageAcknowledge {}

worth_program! {
    pub struct Shop;
    name: "shop",
    version: 1,
    entities: [Payment],
    records: [WebhookInbox, ExternalCursor, WebhookReply],
    queries: [Payments],
    actions: [RecordPayment, StageRecordPayment, Notify, Acknowledge, StageAcknowledge, AppendWebhook],
    effects: [
        ShipmentNotice, PartnerAck,
        InboxDelivery<Billing>, InboxDelivery<Partner>, InboxDelivery<Mirror>,
        InboxDelivery<Notices>, InboxDelivery<Staged>, InboxDelivery<StagedReplies>,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(namespace = "shop.invoice_paid")]
pub struct InvoicePaid {
    pub invoice: u64,
    pub seq: u64,
    pub amount: u64,
}

/// The payment provider: HMAC-signed, ordered per invoice.
pub struct Billing;

impl WorthWebhook for Billing {
    const PROVIDER: &'static str = "billing";
    const DESTINATION: u64 = 0x5745_4201;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = BILLING;
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    const ORDER: OutOfOrderPolicy = OutOfOrderPolicy::IgnoreStale;
    type Event = InvoicePaid;
    type Admit = RecordPayment;

    fn version(event: &InvoicePaid) -> ExternalVersion {
        ExternalVersion {
            subject: event.invoice.to_le_bytes().to_vec(),
            seq: event.seq,
        }
    }
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(namespace = "shop.shipment_notice")]
pub struct ShipmentNotice {
    pub order: u64,
}

impl WorthEffect for ShipmentNotice {
    const DESTINATION: u64 = 0x5348_0001;
    const OPERATION: u64 = 1;
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(namespace = "shop.partner_ack")]
pub struct PartnerAck {
    pub effect: u64,
    pub event: [u8; 32],
}

/// The partner's replies: Worth-to-Worth, each answering one notice.
pub struct Partner;

impl WorthWebhook for Partner {
    const PROVIDER: &'static str = "partner";
    const DESTINATION: u64 = 0x5745_4202;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = PARTNER;
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    const ORDER: OutOfOrderPolicy = OutOfOrderPolicy::IgnoreStale;
    type Event = PartnerAck;
    type Admit = Acknowledge;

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
}

/// The billing admission: one payment row in the shop's scope.
pub fn record<A: worth_query_decl::Writes<Payment>>(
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
        let (home, _) = Home::<Shop>::open(media, config(id, &clock))?;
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
        } = self;
        let id = home.home_id();
        drop((ingress, home));
        disk.crash();
        let (home, _) = Home::<Shop>::open(RamMedia::new(&disk), config(id, &clock))?;
        let ingress = WorthWebhookIngress::open(home.clone())?;
        Ok(Self {
            clock,
            disk,
            home,
            ingress,
            people,
            kms,
            scope,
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
        Ok(self.ingress.mount(config, WebhookAdmission::new(record))?)
    }

    pub fn worker<V: WebhookVerifier>(
        &self,
        mount: &WebhookMount<Shop, Billing, V>,
    ) -> Test<HomeWorker<'static, Shop>> {
        Ok(mount.serve(self.home.worker()).build()?)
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

/// The Standard Webhooks headers of event `id`, sent at `seconds`, over
/// `body`, tagged by HMAC-SHA256 under `secret`.
pub fn signed(secret: &[u8], id: &str, seconds: u64, body: &[u8]) -> Test<HeaderMap> {
    let content = [format!("{id}.{seconds}.").as_bytes(), body].concat();
    let tag = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, secret), &content);
    headers(
        id,
        seconds,
        &format!("v1,{}", STANDARD.encode(tag.as_ref())),
    )
}

pub fn headers(id: &str, seconds: u64, signature: &str) -> Test<HeaderMap> {
    let mut headers = HeaderMap::new();
    for (name, value) in [
        ("webhook-id", id.to_owned()),
        ("webhook-timestamp", seconds.to_string()),
        ("webhook-signature", signature.to_owned()),
    ] {
        headers.insert(HeaderName::from_static(name), HeaderValue::try_from(value)?);
    }
    Ok(headers)
}

pub fn paid(invoice: u64, seq: u64) -> Test<Vec<u8>> {
    let event = InvoicePaid {
        invoice,
        seq,
        amount: 100 * seq,
    };
    Ok(worth_value::encode_column(&event)?.into_vec())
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
