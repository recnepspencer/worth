//! A purchase desk as it runs: its identity provider on the same clock,
//! the ERP's sync and pricing plugins installed from manifests their
//! publisher signed, a buyer signed in with a passkey who delegated its
//! order rights to the sync plugin, a procurement lead, and both front
//! doors.
use std::error::Error as StdError;
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::Duration;

use http::HeaderMap;
use worth_http::WorthHttpServer;
use worth_jobs::COMPLETE_PATH;
use worth_jobs::{
    InboxKey, InstalledPlugin, JobAuthority, JobId, PluginManifest, PluginManifestSpec,
    SignedJobLease,
};
use worth_query_decl::{EntityId, Timestamp};
use worth_query_host::{FreshAuthProof, HomeId, KeyProvider, KmsScope, Session};
use worth_query_open::{CursorKey, HomeConfig, LocalKmsProvider, ManualClock, RamDisk, RamMedia};
use worth_query_ops::HomeWorker;
use worth_sso::{
    HybridSigningKey, Identity, KeyCustody, MasterKey, SecretBinding, SecretEnvelope, SsoConfig,
    SubjectId,
};
use worth_workshop::{
    erp_pricing_manifest, erp_sync_manifest, ErpAck, ErpConnector, NewLine, NewOrder, OrderView,
    PriceEvent, PriceMount, PurchaseDesk, ShipmentEvent, ShipmentMount, Workshop,
};

use super::buyer::{Browser, Buyer};
use super::wire::{request, Reply};

pub type Test<T = ()> = Result<T, Box<dyn StdError>>;

pub const START: i64 = 1_700_000_000_000_000;
pub const HOME: HomeId = HomeId::from_bytes([81; 16]);
pub const IDP: HomeId = HomeId::from_bytes([82; 16]);
pub const ORIGIN: &str = "https://app.example.com";
pub const AUDIENCE: &str = "workshop";
/// Order 1: two lines, the first at 1.25 a bolt.
pub const ORDER: u64 = 1;
pub const BOLTS: (u64, u64) = (ORDER, 1);
pub const BOLT_PRICE: i64 = 125;

pub fn subject(n: u8) -> SubjectId {
    SubjectId::new([3; 16], [n; 16])
}

fn binding<'a>(scope: &'a KmsScope, label: &'static str) -> SecretBinding<'a> {
    SecretBinding {
        home: HOME,
        entity: EntityId::from_le_bytes([0; 16]),
        aspect: "workshop.keys",
        field: label,
        scope,
    }
}

/// A fresh hybrid key, never stored.
pub fn key(label: &'static str) -> Test<HybridSigningKey> {
    let kms = LocalKmsProvider::from_master_key(MasterKey::hybrid([13; 32]));
    Ok(HybridSigningKey::create(&kms, binding(&KmsScope::new("workshop.keys")?, label))?.0)
}

/// The desk's lease key, sealed as a deployment keeps it.
pub struct LeaseCustody {
    kms: LocalKmsProvider,
    scope: KmsScope,
    sealed: SecretEnvelope,
}

impl LeaseCustody {
    pub fn new() -> Test<Self> {
        let kms = LocalKmsProvider::from_master_key(MasterKey::hybrid([19; 32]));
        let scope = KmsScope::new("workshop.leases")?;
        let (_, sealed) = HybridSigningKey::create(&kms, binding(&scope, "lease"))?;
        Ok(Self { kms, scope, sealed })
    }

    pub fn open(&self) -> Test<HybridSigningKey> {
        Ok(HybridSigningKey::open(
            &self.kms,
            binding(&self.scope, "lease"),
            &self.sealed,
        )?)
    }
}

/// One installed plugin and its remote half.
pub struct Plugin {
    pub installed: InstalledPlugin,
    pub connector: ErpConnector,
}

/// The standard order: 100 bolts at 1.25 and 100 nuts at 0.40.
pub fn order(number: u64) -> NewOrder {
    NewOrder {
        number,
        supplier: "Acme Fasteners".into(),
        budget_cents: 5_000_000,
        internal_note: "walk away above 2.00 a bolt".into(),
        lines: vec![
            NewLine {
                sku: "BOLT-M8".into(),
                quantity: 100,
                unit_price_cents: BOLT_PRICE,
            },
            NewLine {
                sku: "NUT-M8".into(),
                quantity: 100,
                unit_price_cents: 40,
            },
        ],
    }
}

pub fn config(id: HomeId, clock: &Arc<ManualClock>) -> HomeConfig {
    HomeConfig::new(id, clock.clone(), CursorKey::new([5; 32]))
}

pub struct World {
    pub clock: Arc<ManualClock>,
    pub desk: PurchaseDesk,
    pub buyer_door: WorthHttpServer<Workshop>,
    pub erp_door: WorthHttpServer<Workshop>,
    pub sync: Plugin,
    pub pricing: Plugin,
    pub shipments: ShipmentMount,
    pub prices: PriceMount,
    pub buyer: Buyer,
    pub lead: EntityId,
    /// The buyer's delegation of its order rights to the sync plugin.
    pub delegation: JobAuthority,
    pub leases: Arc<LeaseCustody>,
    pub publisher: HybridSigningKey,
}

impl World {
    pub fn open() -> Test<Self> {
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(START)));
        Self::open_as(HOME, clock, Arc::new(LeaseCustody::new()?))
    }

    /// A desk whose home is `id`, reading time from `clock` and signing
    /// leases with the key `leases` keeps.
    pub fn open_as(id: HomeId, clock: Arc<ManualClock>, leases: Arc<LeaseCustody>) -> Test<Self> {
        let provider: Arc<dyn KeyProvider> = Arc::new(LocalKmsProvider::from_master_key(
            MasterKey::hybrid([17; 32]),
        ));
        let custody = KeyCustody {
            provider,
            scope: KmsScope::new("workshop.idp")?,
            home: IDP,
        };
        let (identity, _) = worth_query_open::HomeBuilder::<Identity>::new(
            RamMedia::new(&RamDisk::new()),
            config(IDP, &clock),
        )
        .provide(custody.clone())
        .open()?;
        let sso = SsoConfig::new(ORIGIN)?
            .login_ui("/login")
            .audience(AUDIENCE);
        let media = RamMedia::new(&RamDisk::new());
        let desk = PurchaseDesk::open(
            media,
            config(id, &clock),
            (&identity, &custody, sso),
            leases.open()?,
        )?;
        // The price gate alone cannot admit a quorum-required webhook.
        desk.require_distinct_approver()?;
        let publisher = key("publisher")?;
        let sync = install(&desk, &publisher, |k| erp_sync_manifest("erp-sync", k))?;
        let pricing = install(&desk, &publisher, |k| {
            erp_pricing_manifest("erp-pricing", k)
        })?;
        let shipments =
            desk.mount_shipments(&sync.installed, sync.connector.key().verifying_key())?;
        let prices =
            desk.mount_prices(&pricing.installed, pricing.connector.key().verifying_key())?;
        let buyer_door = desk.buyer_server()?;
        let erp_door = desk.integration_server(&shipments, &prices)?;
        let principal = desk.enroll_buyer(subject(1))?;
        let buyer = Buyer::sign_in(&buyer_door, desk.sso().identity(), subject(1), principal)?;
        let lead = desk.enroll_lead(subject(2))?;
        let delegation = desk.delegate(&desk.home().session(principal)?, &sync.installed)?;
        Ok(Self {
            clock,
            desk,
            buyer_door,
            erp_door,
            sync,
            pricing,
            shipments,
            prices,
            buyer,
            lead,
            delegation,
            leases,
            publisher,
        })
    }

    pub fn session(&self, who: EntityId) -> Test<Session<Workshop>> {
        Ok(self.desk.home().session(who)?)
    }

    pub fn buyer_session(&self) -> Test<Session<Workshop>> {
        self.session(self.buyer.principal)
    }

    /// The buyer drafts the standard order `number`.
    pub fn draft(&self, number: u64) -> Test {
        Ok(self.desk.draft(&self.buyer_session()?, &order(number))?)
    }

    /// The buyer drafts and submits order `number` under its delegation.
    pub fn submit(&self, number: u64) -> Test<JobId> {
        self.draft(number)?;
        Ok(PurchaseDesk::submit(
            &self.buyer_session()?,
            number,
            self.delegation,
        )?)
    }

    /// Order `number` as the buyer reads it.
    pub fn order(&self, number: u64) -> Test<OrderView> {
        let found = self.desk.order(&self.buyer_session()?, number)?;
        Ok(found.ok_or("the buyer sees the order")?)
    }

    /// One worker serving the sync plugin's leases and both providers'
    /// admissions, and where the sync leases arrive.
    pub fn worker(&self) -> Test<(HomeWorker<'static, Workshop>, Receiver<SignedJobLease>)> {
        let (sent, leased) = mpsc::channel();
        let deliver = move |job: worth_jobs::LeasedJob<_>| {
            sent.send(job.lease)
                .map_err(|_| worth_jobs::Error::InvalidConfig)
        };
        let worker = self.desk.serve_sync(
            &self.sync.installed,
            worth_query_ops::HomeWorkerBuilder::new(self.desk.home()),
            deliver,
        )?;
        let worker = self.prices.serve(self.shipments.serve(worker));
        Ok((worker.build()?, leased))
    }

    /// Runs `worker` through its wakes, the clock following, until `done`.
    pub fn pump(
        &self,
        worker: &mut HomeWorker<'static, Workshop>,
        done: impl Fn() -> Test<bool>,
    ) -> Test {
        for _ in 0..256 {
            worker.drain_due()?;
            if done()? {
                return Ok(());
            }
            let now = u64::try_from(self.desk.home().clock()?.unix_micros())?;
            let next = worker.next_wake().map_or(now + 60_000_000, |at| at.get());
            self.clock
                .advance(Duration::from_micros(next.saturating_sub(now).max(1)))?;
            worker.wake();
        }
        Err("the worker never settled".into())
    }

    /// Moves the clock on by `by`.
    pub fn advance(&self, by: Duration) -> Test {
        Ok(self.clock.advance(by)?)
    }

    /// The sync plugin's completion of `lease` as ERP order `erp_order`
    /// for order `number`,
    /// posted to the integration door.
    pub fn complete(&self, lease: &SignedJobLease, number: u64, erp_order: u64) -> Test<Reply> {
        let body = ErpConnector::completion(lease, &ErpAck { number, erp_order })?;
        let headers = "Content-Type: application/octet-stream\r\n";
        self.erp_door
            .exchange(&request("POST", COMPLETE_PATH, headers, &body))
    }

    /// The ERP's shipment event, relayed by the sync plugin as delivery `id`.
    pub fn ship(&self, id: &str, (number, seq): (u64, u64), status: u64) -> Test<InboxKey> {
        let event = ShipmentEvent {
            number,
            seq,
            status,
        };
        let (headers, body) =
            self.sync
                .connector
                .signed_event(id, self.desk.home().clock()?, &event)?;
        Ok(self.shipments.receive(&headers, &body)?.key)
    }

    /// A supplier's price change beyond tolerance, relayed by the pricing
    /// plugin straight to its mount.
    pub fn reprice(
        &self,
        id: &str,
        (number, line): (u64, u64),
        seq: u64,
        price: i64,
    ) -> Test<InboxKey> {
        let event = PriceEvent {
            number,
            line,
            seq,
            unit_price_cents: price,
        };
        let relayed = self.price_change(id, &event)?;
        let (headers, body) = relayed.ok_or("a move within tolerance relays nothing")?;
        Ok(self.prices.receive(&headers, &body)?.key)
    }

    /// The pricing plugin's relay of `event`, quoted against the price the
    /// line's buyer approved: `None` within tolerance.
    pub fn price_change(&self, id: &str, event: &PriceEvent) -> Test<Option<(HeaderMap, Vec<u8>)>> {
        let order = self.order(event.number)?;
        let line = order.lines.iter().find(|l| l.line == event.line);
        let approved = line.ok_or("the quoted line")?.approved_unit_price_cents;
        let at = self.desk.home().clock()?;
        Ok(self
            .pricing
            .connector
            .price_change(id, at, approved, event)?)
    }

    /// A fresh step-up for the buyer's acceptance of a price on `line`.
    pub fn step_up(&mut self, line: (u64, u64), price: i64) -> Test<FreshAuthProof> {
        let intent = self
            .buyer_session()?
            .action_intent(worth_workshop::AcceptPrice {
                line: worth_workshop::line_ref(line.0, line.1)?,
                price,
            })?;
        self.buyer
            .step_up(&self.buyer_door, self.desk.issuer(), line, intent)
    }

    /// `plugin`'s workload token, from the provider's `/oauth/token`.
    pub fn token(&self, plugin: &Plugin, jti: u8) -> Test<String> {
        let expires =
            Timestamp::from_unix_micros(self.desk.home().clock()?.unix_micros() + 60_000_000);
        let form = plugin.connector.token_request([jti; 16], expires)?;
        let reply = self.buyer_door.form("/oauth/token", &form)?;
        let token = worth_workshop::access_token(reply.text()?).ok_or("no token issued")?;
        Ok(token.to_owned())
    }
}

/// Installs the plugin `spec` describes, under a key of its own, from a
/// manifest `publisher` signed.
fn install(
    desk: &PurchaseDesk,
    publisher: &HybridSigningKey,
    spec: impl Fn(&worth_sso::HybridVerifyingKey) -> PluginManifestSpec,
) -> Test<Plugin> {
    let key = key("plugin")?;
    let signed = PluginManifest::new(spec(key.verifying_key()))?.sign_pq(publisher)?;
    let manifest = PluginManifest::verify_pq(&signed, publisher.verifying_key(), &[])?;
    let installed = desk.install(manifest)?;
    let connector = ErpConnector::new(key, &installed, ORIGIN);
    Ok(Plugin {
        installed,
        connector,
    })
}

#[test]
fn all_150_orders_include_their_share_of_400_lines() -> Test {
    let world = World::open()?;
    let buyer = world.buyer_session()?;
    for number in 1..=150 {
        let mut draft = order(number);
        if number > 50 {
            draft.lines.push(NewLine {
                sku: "washer".into(),
                quantity: 1,
                unit_price_cents: 1000 + i64::try_from(number)?,
            });
        }
        world.desk.draft(&buyer, &draft)?;
    }
    let last = world.order(150)?;
    assert_eq!(last.total_cents, worth_query_host::Reduced::Complete(17650));
    let orders = world.desk.orders(&buyer)?;
    assert_eq!(orders.len(), 150);
    assert_eq!(orders.last(), Some(&last));
    for (number, view) in (1..=150).zip(orders) {
        assert_eq!(view.number, number);
        assert_eq!(view.lines.len(), if number > 50 { 3 } else { 2 });
        assert_eq!(
            view.total_cents,
            worth_query_host::Reduced::Complete(if number > 50 {
                17500 + i64::try_from(number)?
            } else {
                16500
            })
        );
    }
    Ok(())
}

#[test]
fn enrollment_publishes_principal_and_all_grants_in_one_commit() -> Test {
    let w = World::open()?;
    let ops = worth_query_ops::OpsHome::new(w.desk.home());
    let before = ops.fence_tail()?;
    let buyer = w.desk.enroll_buyer(subject(33))?;
    assert_eq!(ops.fence_tail()?, before + 1);
    w.desk.draft(&w.session(buyer)?, &order(ORDER))?;
    Ok(())
}

#[test]
fn a_partial_line_grant_never_turns_a_visible_subtotal_into_the_order_total() -> Test {
    use worth_query_decl::{Ability, Rights};
    use worth_query_host::{Grant, GrantTarget, MAIN};
    let w = World::open()?;
    let mut purchase = order(ORDER);
    for (line, cents) in purchase.lines.iter_mut().zip([1_000, 5_000]) {
        line.quantity = 1;
        line.unit_price_cents = cents;
    }
    w.desk.draft(&w.buyer_session()?, &purchase)?;
    let home = w.desk.home();
    let first = worth_workshop::line_ref(ORDER, 1)?;
    let order = worth_workshop::order_ref(ORDER)?;
    let (who, _) = home.govern(|tx| {
        let who = tx.set_principal(b"partial", true)?;
        for (name, target) in [
            ("main", GrantTarget::Branch(MAIN)),
            ("order", GrantTarget::Entity(order.id())),
            ("first", GrantTarget::Entity(first.id())),
        ] {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(name.as_bytes()),
                who,
                Rights::of(&[Ability::Read, Ability::Enter]),
                target,
            ))?;
        }
        Ok::<_, worth_query_host::Error>(who)
    })?;
    let seen = w
        .desk
        .order(&w.session(who)?, ORDER)?
        .ok_or("missing order")?;
    assert_eq!(seen.lines.len(), 1);
    assert_eq!(
        seen.lines
            .first()
            .ok_or("missing visible line")?
            .line_total_cents,
        1_000
    );
    assert_eq!(seen.total_cents, worth_query_host::Reduced::Undisclosed);
    assert_eq!(
        w.order(ORDER)?.total_cents,
        worth_query_host::Reduced::Complete(6_000)
    );
    Ok(())
}
