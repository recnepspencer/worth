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
    JobDispatch, JobHost, JobId, LeasedJob, PluginAdmission, PluginHost, PluginManifest,
    PluginManifestSpec, SignedJobLease, WebhookConfig, WebhookMount, WebhookRouteSpec, WorthJob,
    WorthWebhook, WorthWebhookIngress,
};
use worth_query_decl::lowering::{Declares, Effect};
use worth_query_decl::{Ability, EntityId, EntityRef, PurposeId, Rights, Timestamp};
use worth_query_host::{
    Grant, GrantTarget, Home, HomeId, KeyProvider, KmsScope, Run, Session, SnapshotRead, Standing,
    MAIN,
};
use worth_query_open::{CursorKey, HomeConfig, LocalKmsProvider, ManualClock, RamDisk, RamMedia};
use worth_query_ops::HomeWorker;
use worth_sso::{HybridSigningKey, Identity, IdentityHome, KeyCustody};
use worth_store::FaultPlan;
use worth_value::{Clock, MasterKey, SecretBinding};

pub use super::plugin_mart::{
    checked_mart as checked, Due, ErpEvents, FileDue, FileOrder, FileVault, Filing, Filings, Mart,
    OrderSeq, Orders, RequestShip, RequestSync, ShipOrder, SyncOrder, CATALOG, ENDPOINT, ERP, HOME,
    IDP, LEASE, SCOPE, SHIPPING, VAULT,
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
        let (home, _) = checked(worth_query_open::HomeBuilder::<Mart>::new(
            media,
            config(HOME, &clock),
        ))
        .open()?;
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
}
mod dispatch;

fn open_idp(
    media: RamMedia,
    clock: Arc<dyn Clock>,
    kms: &Arc<LocalKmsProvider>,
) -> Test<IdentityHome> {
    let config = HomeConfig::new(IDP, clock, CursorKey::new([5; 32]));
    let provider: Arc<dyn KeyProvider> = kms.clone();
    let custody = KeyCustody {
        provider,
        scope: KmsScope::new("mart.idp")?,
        home: IDP,
    };
    let (home, _) = worth_query_open::HomeBuilder::<Identity>::new(media, config)
        .provide(custody.clone())
        .open()?;
    Ok(IdentityHome::open(home, custody)?)
}
