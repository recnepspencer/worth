//! A real home whose payment provider posts HMAC-signed webhooks through
//! the durable inbox, a worker the simulator drives to admit them, and the
//! oracle's own record of every delivery, cursor and payment beside them.
//! A ledger provider's payments are staged: each waits on an intake branch
//! until a lead lands or rejects it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use aws_lc_rs::hmac;
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use http::{HeaderMap, HeaderName, HeaderValue};
use worth_jobs::{
    AdmissionMode, AppendWebhook, Error, ExternalCursor, ExternalVersion, HmacAlg, HmacVerifier,
    InboxDelivery, InboxKey, OutOfOrderPolicy, SealedSecret, StagingPolicy, WebhookAdmission,
    WebhookConfig, WebhookInbox, WebhookMount, WebhookReply, WorthWebhook, WorthWebhookIngress,
};
use worth_query_decl::{
    worth_program, BranchAuthorization, Declares, Effect, RebacPolicy, WorthAction,
    WorthBinaryValue, WorthQuery, WorthSchema,
};
use worth_query_host::{
    Ability, BranchId, CursorKey, Draft, EntityId, Grant, GrantTarget, Home, HomeConfig, HomeId,
    HomeWorker, KmsScope, LocalKmsProvider, ManualClock, PurposeId, RamDisk, RamMedia, Rights,
    ScopeKey, Timestamp, WorthEffect, MAIN,
};
use worth_value::{MasterKey, SecretBinding};

use super::super::coverage::Coverage;

pub const HOME: HomeId = HomeId::from_bytes([61; 16]);
pub const FORK: HomeId = HomeId::from_bytes([62; 16]);
pub const SCOPE: ScopeKey = ScopeKey::new(4);
pub const START: i64 = 1_700_000_000_000_000;
/// The provider's body limit, small so a simulator can exceed it cheaply.
pub const MAX_BODY: usize = 1024;
pub const WINDOW: i64 = 300_000_000;
pub const INVOICES: u64 = 3;
/// The ledger's invoices, numbered apart from the billing provider's.
pub const LEDGER_INVOICES: std::ops::RangeInclusive<u64> = 101..=102;
/// Two intakes open at most; each lands on the lead's word.
pub const INTAKE: StagingPolicy = StagingPolicy {
    branch_prefix: "intake/ledger",
    max_open_branches: 2,
    require_quorum: false,
};

#[derive(WorthSchema)]
#[worth(entity = "till.payment")]
pub struct Payment {
    pub invoice: u64,
    pub seq: u64,
}

#[derive(WorthQuery)]
#[worth(query = "till.payments", from = Payment, ability = Read, order_by(seq))]
pub struct Payments;

#[derive(WorthAction)]
#[worth(
    action = "till.record_payment",
    writes(Payment, WebhookInbox, ExternalCursor, WebhookReply)
)]
pub struct RecordPayment {}

#[derive(WorthAction)]
#[worth(action = "till.notify", writes(Payment), effect = external)]
pub struct Notify {}

worth_program! {
    pub struct Till;
    name: "till",
    version: 1,
    entities: [Payment],
    records: [WebhookInbox, ExternalCursor, WebhookReply],
    queries: [Payments],
    actions: [RecordPayment, Notify, AppendWebhook],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(namespace = "till.invoice_paid")]
pub struct InvoicePaid {
    pub invoice: u64,
    pub seq: u64,
}

pub struct Billing;

impl WorthWebhook for Billing {
    const PROVIDER: &'static str = "billing";
    const DESTINATION: u64 = 0x5449_4c01;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = PurposeId::new(21);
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

impl Declares<Effect, InboxDelivery<Billing>> for Till {}

/// A ledger whose payments are quarantined, signed under its own secret.
pub struct Ledger;

impl WorthWebhook for Ledger {
    const PROVIDER: &'static str = "ledger";
    const DESTINATION: u64 = 0x5449_4c03;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = PurposeId::new(21);
    const ADMISSION: AdmissionMode = AdmissionMode::StagingBranch(INTAKE);
    const ORDER: OutOfOrderPolicy = OutOfOrderPolicy::IgnoreStale;
    type Event = InvoicePaid;
    type Admit = RecordPayment;

    fn version(event: &InvoicePaid) -> ExternalVersion {
        Billing::version(event)
    }
}

impl Declares<Effect, InboxDelivery<Ledger>> for Till {}

/// The ledger's signing secret; it never rotates.
pub const LEDGER_SECRET: &[u8] = b"whsec-ledger-0123456789abcdef";

/// A notice the home sends out signed; an environment fork never does.
#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(namespace = "till.receipt_notice")]
pub struct Notice {
    pub order: u64,
}

impl WorthEffect for Notice {
    const DESTINATION: u64 = 0x5449_4c02;
    const OPERATION: u64 = 1;
}

impl Declares<Effect, Notice> for Till {}

pub fn record(d: &mut Draft<'_, Till, RecordPayment>, event: &InvoicePaid) -> Result<(), Error> {
    d.in_scope(SCOPE).insert(Payment {
        invoice: event.invoice,
        seq: event.seq,
    })?;
    Ok(())
}

pub fn config(id: HomeId, clock: &Arc<ManualClock>) -> HomeConfig {
    HomeConfig::new(id, clock.clone(), CursorKey::new([8; 32]))
}

pub fn binding<'a>(scope: &'a KmsScope, field: &'static str) -> SecretBinding<'a> {
    SecretBinding {
        home: HOME,
        entity: EntityId::from_le_bytes([0; 16]),
        aspect: "till.webhook_secret",
        field,
        scope,
    }
}

/// The provider's signing secret of rotation `generation`.
pub fn secret(generation: usize) -> Vec<u8> {
    format!("whsec-generation-{generation:04}-0123456789").into_bytes()
}

/// How the oracle expects an inbox entry to stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expect {
    Accepted,
    Admitted,
    Quarantined,
    Superseded(u64),
    Malformed,
}

/// One delivery the inbox appended, in append order.
pub struct Entry {
    /// The invoice and sequence it pays; `None` for a junk body.
    pub paid: Option<(u64, u64)>,
    pub key: InboxKey,
    pub expect: Expect,
    /// The ledger's: quarantined on `intake`, which is `closed` once it
    /// landed or was rejected.
    pub staged: bool,
    pub intake: Option<BranchId>,
    pub closed: bool,
}

pub struct People {
    pub billing: EntityId,
    pub reader: EntityId,
    /// The ledger's integration principal: it enters and reads `MAIN`
    /// and writes rows only on its intakes.
    pub importer: EntityId,
    /// Merges into `MAIN` and deletes intakes.
    pub lead: EntityId,
}

pub type Mount = WebhookMount<Till, Billing, HmacVerifier>;
pub type LedgerMount = WebhookMount<Till, Ledger, HmacVerifier>;

pub struct World {
    pub clock: Arc<ManualClock>,
    pub disk: RamDisk,
    pub home: Home<Till>,
    pub ingress: WorthWebhookIngress<Till>,
    pub people: People,
    pub kms: LocalKmsProvider,
    pub scope: KmsScope,
    /// The provider's secret rotation, the mount verifying it and the
    /// worker admitting what it appends.
    pub generation: usize,
    pub mount: Mount,
    pub ledger: LedgerMount,
    pub worker: HomeWorker<'static, Till>,
    /// The oracle: every appended entry by event id, in append order, the
    /// highest sequence admitted per invoice and the payments on `MAIN`.
    pub entries: Vec<Entry>,
    pub ids: BTreeMap<String, usize>,
    pub cursor: BTreeMap<u64, u64>,
    pub payments: BTreeSet<(u64, u64)>,
    /// Payments an undo took back; their deliveries never land again.
    pub undone: BTreeSet<(u64, u64)>,
    pub junk: u64,
    pub coverage: Coverage,
}

impl World {
    pub fn create() -> Self {
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(START)));
        let disk = RamDisk::new();
        let (home, _) =
            Home::<Till>::open(RamMedia::new(&disk), config(HOME, &clock)).expect("a home");
        let people = enroll(&home);
        let ingress = WorthWebhookIngress::open(home.clone()).expect("an ingress");
        let kms = LocalKmsProvider::from_master_key(MasterKey::hybrid([6; 32]));
        let scope = KmsScope::new("till.webhooks").expect("a scope");
        let mount = mounted(&ingress, &kms, &scope, &people, 0);
        let ledger = ledger(&ingress, &kms, &scope, &people);
        let worker = serve(&home, &mount, &ledger);
        Self {
            clock,
            disk,
            home,
            ingress,
            people,
            kms,
            scope,
            generation: 0,
            mount,
            ledger,
            worker,
            entries: Vec::new(),
            ids: BTreeMap::new(),
            cursor: BTreeMap::new(),
            payments: BTreeSet::new(),
            undone: BTreeSet::new(),
            junk: 0,
            coverage: Coverage::default(),
        }
    }

    pub fn now(&self) -> i64 {
        self.home.clock().expect("a clock").unix_micros()
    }

    /// The provider rotates: the new secret signs, the last one still
    /// verifies, and the one before that verifies nothing.
    pub fn rotate(&mut self) {
        self.generation += 1;
        self.mount = mounted(
            &self.ingress,
            &self.kms,
            &self.scope,
            &self.people,
            self.generation,
        );
        self.worker = serve(&self.home, &self.mount, &self.ledger);
    }

    /// Crashes the home and opens it again: its ingress, both mounts at
    /// the present rotation and a worker serving them.
    pub fn crash(self) -> Self {
        let Self {
            clock,
            disk,
            home,
            ingress,
            people,
            kms,
            scope,
            generation,
            mount,
            ledger: staged,
            worker,
            ..
        } = self;
        drop((worker, mount, staged, ingress, home));
        disk.crash();
        let (home, _) =
            Home::<Till>::open(RamMedia::new(&disk), config(HOME, &clock)).expect("a reopen");
        let ingress = WorthWebhookIngress::open(home.clone()).expect("an ingress");
        let mount = mounted(&ingress, &kms, &scope, &people, generation);
        let ledger = ledger(&ingress, &kms, &scope, &people);
        let worker = serve(&home, &mount, &ledger);
        Self {
            clock,
            disk,
            home,
            ingress,
            people,
            kms,
            scope,
            generation,
            mount,
            ledger,
            worker,
            ..self
        }
    }

    /// The `(invoice, seq)` of every payment on `branch`.
    pub fn payments_on(&self, branch: BranchId) -> Vec<(u64, u64)> {
        let session = self.home.session(self.people.reader).expect("a reader");
        session.branches().switch(branch).expect("the branch");
        let page = session
            .pin()
            .expect("a pin")
            .query(Payments)
            .expect("payments");
        let rows = page
            .rows()
            .iter()
            .map(|row| row.decode().expect("a payment"));
        rows.map(|row| (row.invoice, row.seq)).collect()
    }

    /// The intakes the oracle holds open, in branch order.
    pub fn intakes(&self) -> Vec<BranchId> {
        let open = self.entries.iter().filter(|e| !e.closed);
        let mut open: Vec<_> = open.filter_map(|e| e.intake).collect();
        open.sort();
        open
    }

    /// Whether every intake the ledger may open is open.
    pub fn full(&self) -> bool {
        self.intakes().len() >= usize::from(INTAKE.max_open_branches)
    }

    /// The `(invoice, seq)` of every payment on `MAIN`.
    pub fn read_payments(&self) -> BTreeSet<(u64, u64)> {
        let session = self.home.session(self.people.reader).expect("a reader");
        let page = session
            .pin()
            .expect("a pin")
            .query(Payments)
            .expect("payments");
        let rows: Vec<_> = page
            .rows()
            .iter()
            .map(|row| {
                let row = row.decode().expect("a payment");
                (row.invoice, row.seq)
            })
            .collect();
        let set: BTreeSet<_> = rows.iter().copied().collect();
        assert_eq!(set.len(), rows.len(), "a payment landed twice: {rows:?}");
        set
    }
}

fn serve(home: &Home<Till>, mount: &Mount, ledger: &LedgerMount) -> HomeWorker<'static, Till> {
    let worker = ledger.serve(mount.serve(home.worker()));
    worker.build().expect("a worker")
}

/// The ledger's mount, admitting as the importer.
fn ledger(
    ingress: &WorthWebhookIngress<Till>,
    kms: &LocalKmsProvider,
    scope: &KmsScope,
    people: &People,
) -> LedgerMount {
    let sealed = HmacVerifier::seal(kms, binding(scope, "ledger"), LEDGER_SECRET).expect("sealed");
    let current = SealedSecret {
        binding: binding(scope, "ledger"),
        envelope: &sealed,
    };
    let verifier = HmacVerifier::open(HmacAlg::Sha256, kms, current, None).expect("a verifier");
    let config = WebhookConfig::new(verifier, people.importer);
    ingress
        .mount(config, WebhookAdmission::new(record))
        .expect("a quarantined mount")
}

fn mounted(
    ingress: &WorthWebhookIngress<Till>,
    kms: &LocalKmsProvider,
    scope: &KmsScope,
    people: &People,
    generation: usize,
) -> Mount {
    let seal = |generation: usize, field| {
        HmacVerifier::seal(kms, binding(scope, field), &secret(generation))
            .expect("a sealed secret")
    };
    let current = seal(generation, "current");
    let previous = generation.checked_sub(1).map(|g| seal(g, "previous"));
    let verifier = HmacVerifier::open(
        HmacAlg::Sha256,
        kms,
        SealedSecret {
            binding: binding(scope, "current"),
            envelope: &current,
        },
        previous.as_ref().map(|envelope| SealedSecret {
            binding: binding(scope, "previous"),
            envelope,
        }),
    )
    .expect("a verifier");
    let mut config = WebhookConfig::new(verifier, people.billing);
    config.max_body_bytes = MAX_BODY;
    ingress
        .mount(config, WebhookAdmission::new(record))
        .expect("a least-privileged mount")
}

/// The body of a payment event.
pub fn paid(invoice: u64, seq: u64) -> Vec<u8> {
    worth_value::encode_column(&InvoicePaid { invoice, seq })
        .expect("a body")
        .into_vec()
}

/// The HMAC-SHA256 tag of event `id`, sent at `seconds`, over `body`.
pub fn tag(secret: &[u8], id: &str, seconds: i64, body: &[u8]) -> Vec<u8> {
    let content = [format!("{id}.{seconds}.").as_bytes(), body].concat();
    hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, secret), &content)
        .as_ref()
        .to_vec()
}

/// The Standard Webhooks headers of event `id` sent at `seconds` with `tag`.
pub fn headers(id: &str, seconds: i64, tag: &[u8]) -> HeaderMap {
    let mut headers = HeaderMap::new();
    for (name, value) in [
        ("webhook-id", id.to_owned()),
        ("webhook-timestamp", seconds.to_string()),
        ("webhook-signature", format!("v1,{}", STANDARD.encode(tag))),
    ] {
        headers.insert(
            HeaderName::from_static(name),
            HeaderValue::try_from(value).expect("a header"),
        );
    }
    headers
}

fn enroll(home: &Home<Till>) -> People {
    let g = home.governance();
    let branch = Rights::of(&[
        Ability::Enter,
        Ability::Commit,
        Ability::Read,
        Ability::Write,
    ]);
    let grant = |name: &str, rows: &[Ability]| {
        let who = g.register_principal(name.as_bytes()).expect("a principal");
        let main = format!("{name}@main");
        g.grant(&Grant::allow(
            g.grant_id(main.as_bytes()),
            who,
            branch,
            GrantTarget::Branch(MAIN),
        ))
        .expect("a branch grant");
        g.grant(&Grant::allow(
            g.grant_id(name.as_bytes()),
            who,
            Rights::of(rows),
            GrantTarget::Scope(SCOPE),
        ))
        .expect("a scope grant");
        who
    };
    // The importer only enters and reads `MAIN`, the lead merges and
    // deletes; neither writes it.
    let (enter, read, rows) = (
        Ability::Enter,
        Ability::Read,
        Rights::of(&[Ability::Read, Ability::Write]),
    );
    let staff = |name: &str, on_main: Rights| {
        let who = g.register_principal(name.as_bytes()).expect("a principal");
        let main = format!("{name}@main");
        let target = GrantTarget::Branch(MAIN);
        g.grant(&Grant::allow(
            g.grant_id(main.as_bytes()),
            who,
            on_main,
            target,
        ))
        .expect("a branch grant");
        let scope = GrantTarget::Scope(SCOPE);
        g.grant(&Grant::allow(g.grant_id(name.as_bytes()), who, rows, scope))
            .expect("a scope grant");
        who
    };
    let lands = Rights::of(&[enter, read, Ability::Merge, Ability::Delete]);
    People {
        billing: grant("billing", &[Ability::Read, Ability::Write]),
        reader: grant("reader", &[Ability::Read]),
        importer: staff("importer", Rights::of(&[enter, read])),
        lead: staff("lead", lands),
    }
}
