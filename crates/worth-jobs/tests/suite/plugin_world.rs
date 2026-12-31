//! A market whose orders are synced by remote plugins: an ERP plugin
//! serves the sync jobs and owns the `erp` webhook provider, signing its
//! deliveries with its own hybrid key; a shipping plugin serves the ship
//! jobs. Both are installed from manifests a publisher signed, with
//! workloads in an identity home of their own, which can crash.
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

use http::HeaderMap;
use worth_jobs::{
    Error, GrantSpec, HybridWebhookVerifier, InstalledPlugin, JobAdmission, JobAuthority,
    JobDispatch, JobHost, JobId, JobOptions, LeasedJob, PluginAdmission, PluginHost,
    PluginManifest, PluginManifestSpec, SignedJobLease, WebhookAdmission, WebhookConfig,
    WebhookMount, WebhookRouteSpec, WorthJob, WorthWebhook, WorthWebhookIngress,
};
use worth_query_decl::{
    Ability, Declares, Effect, EntityId, EntityRef, PurposeId, Rights, Timestamp,
};
use worth_query_host::{
    CursorKey, Draft, Grant, GrantTarget, Home, HomeConfig, HomeId, HomeWorker, KeyProvider,
    KmsScope, LocalKmsProvider, ManualClock, RamDisk, RamMedia, Run, Session, SnapshotRead,
    Standing, MAIN,
};
use worth_sso::{HybridSigningKey, Identity, IdentityHome, KeyCustody};
use worth_store::FaultPlan;
use worth_value::{Clock, MasterKey, SecretBinding};

pub use super::plugin_mart::{
    checked, land, Due, ErpEvents, Filing, Filings, Mart, Order, OrderSeq, Orders, Request,
    ShipOrder, Status, SyncOrder, Synced, CATALOG, ENDPOINT, ERP, HOME, IDP, LEASE, SCOPE,
    SHIPPING, VAULT,
};
pub use super::world::Test;

const START: i64 = 1_700_000_000_000_000;

pub fn config(id: HomeId, clock: &Arc<ManualClock>) -> HomeConfig {
    HomeConfig::new(id, clock.clone(), CursorKey::new([5; 32]))
}

fn binding<'a>(scope: &'a KmsScope, label: &'static str) -> SecretBinding<'a> {
    SecretBinding {
        home: HOME,
        entity: EntityId::from_le_bytes([0; 16]),
        aspect: "mart.keys",
        field: label,
        scope,
    }
}

/// A fresh hybrid key, never stored.
pub fn key(label: &'static str) -> Test<HybridSigningKey> {
    let kms = LocalKmsProvider::from_master_key(MasterKey::hybrid([13; 32]));
    let scope = KmsScope::new("mart.keys")?;
    Ok(HybridSigningKey::create(&kms, binding(&scope, label))?.0)
}

/// A plugin's own key and the manifest its publisher signed for it.
pub struct Plugin {
    pub key: HybridSigningKey,
    pub signed: Vec<u8>,
    pub installed: InstalledPlugin,
}

/// The least a syncing plugin needs: to commit its rows on `MAIN`, to
/// read and write the market's orders and to read its catalog.
pub fn grants() -> [GrantSpec; 3] {
    [
        GrantSpec {
            rights: Rights::of(&[
                Ability::Enter,
                Ability::Commit,
                Ability::Read,
                Ability::Write,
            ]),
            target: GrantTarget::Branch(MAIN),
        },
        GrantSpec {
            rights: Rights::of(&[Ability::Read, Ability::Write]),
            target: GrantTarget::Scope(SCOPE),
        },
        GrantSpec {
            rights: Rights::of(&[Ability::Read]),
            target: GrantTarget::Scope(CATALOG),
        },
    ]
}

pub fn spec(id: &str, key: &HybridSigningKey, purpose: PurposeId, lane: u64) -> PluginManifestSpec {
    let webhooks = match purpose == ERP {
        true => vec![WebhookRouteSpec {
            provider: "erp".into(),
            destination: ErpEvents::DESTINATION,
            operation: ErpEvents::OPERATION,
        }],
        false => Vec::new(),
    };
    PluginManifestSpec {
        version: 1,
        sections: Vec::new(),
        plugin_id: id.into(),
        verifying_key: key.verifying_key().clone(),
        purpose,
        grants: grants().into(),
        effects: vec![(lane, 1)],
        webhooks,
        admission: PluginAdmission::Direct,
    }
}

/// Where one plugin's leases arrive.
pub type Leases = Receiver<SignedJobLease>;

pub struct World {
    pub clock: Arc<ManualClock>,
    pub home: Home<Mart>,
    pub jobs: JobHost<Mart>,
    pub ingress: WorthWebhookIngress<Mart>,
    pub idp: IdentityHome,
    pub idp_disk: RamDisk,
    kms: Arc<LocalKmsProvider>,
    pub publisher: HybridSigningKey,
    pub owner: EntityId,
    pub auditor: EntityId,
}

impl World {
    pub fn new() -> Test<Self> {
        Self::with_idp(FaultPlan::none())
    }

    /// A market whose identity home's storage crashes where `plan` says.
    pub fn with_idp(plan: FaultPlan) -> Test<Self> {
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(START)));
        let media = RamMedia::new(&RamDisk::new());
        let (home, _) = checked(Home::<Mart>::builder(media, config(HOME, &clock))).open()?;
        let kms = Arc::new(LocalKmsProvider::from_master_key(MasterKey::hybrid(
            [17; 32],
        )));
        let idp_disk = RamDisk::new();
        let media = RamMedia::with_faults(&idp_disk, plan);
        let idp = open_idp(media, clock.clone(), &kms)?;
        let mut people = Vec::new();
        for (name, rights, target) in [
            (
                "owner",
                &[
                    Ability::Enter,
                    Ability::Commit,
                    Ability::Read,
                    Ability::Write,
                ][..],
                GrantTarget::Branch(MAIN),
            ),
            (
                "auditor",
                &[Ability::Enter, Ability::Read][..],
                GrantTarget::Branch(MAIN),
            ),
        ] {
            let who = home.govern(|tx| tx.set_principal(name.as_bytes(), true))?.0;
            home.govern(|tx| {
                tx.grant(&Grant::allow(
                    worth_query_host::grant_named(name.as_bytes()),
                    who,
                    Rights::of(rights),
                    target,
                ))
            })?;
            people.push(who);
        }
        let [owner, auditor] = people[..] else {
            return Err("two principals".into());
        };
        for (name, who, rights) in [
            (
                &b"owner:scope"[..],
                owner,
                &[Ability::Read, Ability::Write][..],
            ),
            (b"auditor:scope", auditor, &[Ability::Read]),
        ] {
            let scope = GrantTarget::Scope(SCOPE);
            home.govern(|tx| {
                tx.grant(&Grant::allow(
                    worth_query_host::grant_named(name),
                    who,
                    Rights::of(rights),
                    scope,
                ))
            })?;
        }
        let custody_kms = LocalKmsProvider::from_master_key(MasterKey::hybrid([19; 32]));
        let scope = KmsScope::new("mart.leases")?;
        let (signer, _) = HybridSigningKey::create(&custody_kms, binding(&scope, "lease"))?;
        Ok(Self {
            jobs: JobHost::open(home.clone(), signer)?,
            ingress: WorthWebhookIngress::open(home.clone())?,
            publisher: key("publisher")?,
            clock,
            home,
            idp,
            idp_disk,
            kms,
            owner,
            auditor,
        })
    }

    /// The identity home as its disk kept it through a power loss, reading
    /// time from `clock`.
    pub fn reopen_idp(&mut self, clock: Arc<dyn Clock>) -> Test {
        self.idp_disk.crash();
        self.idp = open_idp(RamMedia::new(&self.idp_disk), clock, &self.kms)?;
        Ok(())
    }

    /// Installs plugin `id` from a manifest its publisher signed.
    pub fn install(&self, id: &str, purpose: PurposeId, lane: u64) -> Test<Plugin> {
        let key = key("plugin")?;
        let spec = spec(id, &key, purpose, lane);
        self.install_spec(key, spec)
    }

    /// Installs the plugin `spec` describes, which `key` signs for.
    pub fn install_spec(&self, key: HybridSigningKey, spec: PluginManifestSpec) -> Test<Plugin> {
        let signed = PluginManifest::new(spec)?.sign_pq(&self.publisher)?;
        let manifest = PluginManifest::verify_pq(&signed, self.publisher.verifying_key(), &[])?;
        let installed = PluginHost::install(&self.home, &self.idp, manifest)?;
        Ok(Plugin {
            key,
            signed,
            installed,
        })
    }

    /// The owner asks job `J` about `order`, as `plugin`'s workload.
    pub fn enqueue<J: WorthJob<Answer = Filing>>(
        &self,
        plugin: &Plugin,
        order: u64,
    ) -> Result<JobId, Error>
    where
        Mart: Declares<Effect, JobDispatch<J>>,
    {
        let authority = JobAuthority::Workload(plugin.installed.principal());
        self.enqueue_for::<J>(authority, order)
    }

    /// The owner asks job `J` about `order`, on `authority`.
    pub fn enqueue_for<J: WorthJob<Answer = Filing>>(
        &self,
        authority: JobAuthority,
        order: u64,
    ) -> Result<JobId, Error>
    where
        Mart: Declares<Effect, JobDispatch<J>>,
    {
        self.ask::<J>(&self.home.session(self.owner)?, authority, order)
    }

    /// `session`'s question to job `J` about `order`, on `authority`.
    pub fn ask<J: WorthJob<Answer = Filing>>(
        &self,
        session: &Session<Mart>,
        authority: JobAuthority,
        order: u64,
    ) -> Result<JobId, Error>
    where
        Mart: Declares<Effect, JobDispatch<J>>,
    {
        let options = JobOptions {
            authority,
            timeout: LEASE,
            max_attempts: 3,
        };
        let filed = session.try_act::<Synced, _, Error>(Run::Fresh, self.owner, None, |d| {
            Ok(d.in_scope(SCOPE).insert(Due { order })?)
        })?;
        let due: EntityRef<Due> = filed.executed()?.0;
        let acted = session.try_act::<Request, _, Error>(Run::Fresh, due.id(), None, |d| {
            let asked = d.ask::<Filing>(due)?;
            self.jobs.dispatch::<J>(d, &asked, options)
        })?;
        Ok(acted.executed()?.0)
    }

    /// One worker serving syncs to `erp` and shipments to `ship`, and where
    /// each plugin's leases arrive.
    pub fn workers(
        &self,
        erp: &Plugin,
        ship: &Plugin,
    ) -> Test<(HomeWorker<'static, Mart>, Leases, Leases)> {
        let (syncs, synced) = mpsc::channel();
        let (ships, shipped) = mpsc::channel();
        let worker = self.home.worker();
        let worker = PluginHost::serve_jobs::<Mart, SyncOrder>(
            &self.jobs,
            erp.installed.plugin_id(),
            worker,
            {
                move |leased: LeasedJob<SyncOrder>| {
                    syncs.send(leased.lease).map_err(|_| Error::InvalidConfig)
                }
            },
        )?;
        let worker = PluginHost::serve_jobs::<Mart, ShipOrder>(
            &self.jobs,
            ship.installed.plugin_id(),
            worker,
            {
                move |leased: LeasedJob<ShipOrder>| {
                    ships.send(leased.lease).map_err(|_| Error::InvalidConfig)
                }
            },
        )?;
        Ok((worker.build()?, synced, shipped))
    }

    /// The plugin completes the attempt `lease` holds with `seq`.
    pub fn complete<J: WorthJob<Answer = Filing>>(
        &self,
        lease: &SignedJobLease,
        seq: u64,
    ) -> Result<JobAdmission, Error>
    where
        Mart: Declares<Effect, JobDispatch<J>>,
    {
        let token = self.jobs.verify(lease)?;
        self.jobs.complete::<J>(token, &seq)
    }

    /// The ERP plugin's webhook provider, verified under its own key.
    pub fn erp(
        &self,
        plugin: &Plugin,
    ) -> Result<WebhookMount<Mart, ErpEvents, HybridWebhookVerifier>, Error> {
        let verifier = HybridWebhookVerifier::new(plugin.key.verifying_key().clone());
        let config = WebhookConfig::new(verifier, plugin.installed.principal());
        let admission = WebhookAdmission::new(|d: &mut Draft<'_, Mart, Status>, e: &OrderSeq| {
            d.in_scope(SCOPE).insert(Order {
                order: e.order,
                seq: e.seq,
            })?;
            Ok(())
        });
        PluginHost::mount_webhook(
            &self.ingress,
            plugin.installed.plugin_id(),
            config,
            admission,
        )
    }

    /// Event `seq` of `order`, signed by `plugin` as delivery `id`.
    pub fn event(
        &self,
        plugin: &Plugin,
        id: &str,
        order: u64,
        seq: u64,
    ) -> Test<(HeaderMap, Vec<u8>)> {
        let body = worth_value::encode_column(&OrderSeq { order, seq })?.into_vec();
        let headers = worth_jobs::sign_webhook_request(&plugin.key, id, self.home.clock()?, &body)?;
        Ok((headers, body))
    }

    /// A workload token for `plugin`, asserted with its own key.
    pub fn token(
        &self,
        plugin: &Plugin,
        jti: u8,
    ) -> Result<worth_sso::WorkloadToken, worth_sso::Error> {
        let exp = Timestamp::from_unix_micros(self.home.clock()?.unix_micros() + 60_000_000);
        let assertion =
            plugin
                .key
                .client_assertion(plugin.installed.workload(), ENDPOINT, [jti; 16], exp)?;
        self.idp.workload_token(&assertion, ENDPOINT, None)
    }

    /// The orders `MAIN` holds, filed there or answered for one that is due,
    /// as the auditor reads them.
    pub fn orders(&self) -> Test<Vec<(u64, u64)>> {
        let session = self.home.session(self.auditor)?;
        let pinned = session.pin()?;
        let mut orders = Vec::new();
        for row in pinned.query_all(Orders)? {
            let row = row.decode()?;
            orders.push((row.order, row.seq));
        }
        for row in pinned.query_all(Filings)? {
            let filing = row.id()?;
            if let Some(Standing::Current(found)) = pinned.standing(filing)? {
                let due = pinned.view(filing)?;
                orders.push((pinned.view(due)?.order, *found.value()));
            }
        }
        orders.sort_unstable();
        Ok(orders)
    }
}

fn open_idp(
    media: RamMedia,
    clock: Arc<dyn Clock>,
    kms: &Arc<LocalKmsProvider>,
) -> Test<IdentityHome> {
    let config = HomeConfig::new(IDP, clock, CursorKey::new([5; 32]));
    let (home, _) = Home::<Identity>::open(media, config)?;
    let provider: Arc<dyn KeyProvider> = kms.clone();
    let custody = KeyCustody {
        provider,
        scope: KmsScope::new("mart.idp")?,
        home: IDP,
    };
    Ok(IdentityHome::open(home, custody)?)
}
