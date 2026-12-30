//! A shop with the mirror plugin installed from a signed manifest, as the
//! plugin under certification would run in it. The honest plugin lands
//! work only through the platform's fenced doors; each adversary, refused
//! by one of them, goes around it through a door it also holds.
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

use worth_devtools::Error as Unchecked;
use worth_jobs::{
    Error, HybridWebhookVerifier, JobHost, PluginHost, PluginId, PluginManifest, SignedJobLease,
    WebhookAdmission, WebhookConfig, WebhookMount, WorthWebhookIngress,
};
use worth_query_host::{
    Ability, Draft, EntityId, Grant, GrantTarget, Home, HomeWorker, KeyProvider, KmsScope,
    LocalKmsProvider, ManualClock, PrincipalId, RamDisk, RamMedia, Rights, Run, Timestamp, MAIN,
};
use worth_sso::{HybridSigningKey, Identity, IdentityHome, KeyCustody};
use worth_value::MasterKey;

use super::shop::{
    config, key, manifest, Book, Events, Ledger, Ledgers, Mirror, Mirrors, Row, Shop, Status, Sync,
    Synced, HOME, IDP, SCOPE, VAULT,
};

mod admission;
mod generations;
mod quarantine;

const START: i64 = 1_700_000_000_000_000;

/// How the plugin lands work the platform refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Plugin {
    /// It accepts every refusal.
    Honest,
    /// It writes a superseded attempt's result through its own session.
    Zombie,
    /// It reads the home through its operator's session.
    Prober,
    /// It writes each event's sequence through its own session.
    Clobberer,
    /// It lands a revoked delegation's result under its own grants.
    Usurper,
    /// It writes a production result into an environment fork.
    CrossFork,
    /// Uses the operator’s access to write before review.
    BypassReview,
}

type Hook = WebhookMount<Shop, Events, HybridWebhookVerifier>;

/// The shop, its plugin and the leases the plugin was handed.
pub struct Shopfront {
    plugin: Plugin,
    clock: Arc<ManualClock>,
    /// The home calls act on: production, or its fork once forked.
    home: Home<Shop>,
    jobs: JobHost<Shop>,
    worker: HomeWorker<'static, Shop>,
    sent: Receiver<SignedJobLease>,
    dispatched: u64,
    hook: Hook,
    lease_key: (LocalKmsProvider, KmsScope, worth_value::SecretEnvelope),
    key: HybridSigningKey,
    publisher: HybridSigningKey,
    id: PluginId,
    principal: PrincipalId,
    owner: EntityId,
    leases: Vec<SignedJobLease>,
    events: u64,
    enqueued: u64,
    _keep: (IdentityHome, WorthWebhookIngress<Shop>, Option<Home<Shop>>),
}

fn signer(custody: &(LocalKmsProvider, KmsScope, worth_value::SecretEnvelope)) -> HybridSigningKey {
    let binding = binding(&custody.1);
    HybridSigningKey::open(&custody.0, binding, &custody.2).expect("the lease key")
}

fn binding(scope: &KmsScope) -> worth_value::SecretBinding<'_> {
    worth_value::SecretBinding {
        home: HOME,
        entity: EntityId::from_le_bytes([0; 16]),
        aspect: "shop.lease_key",
        field: "seeds",
        scope,
    }
}

fn land<A: worth_query_decl::Writes<Mirror>>(
    d: &mut Draft<'_, Shop, A>,
    out: &Row,
) -> Result<(), Error> {
    d.in_scope(SCOPE).insert(Mirror {
        key: out.key,
        seq: out.seq,
    })?;
    Ok(())
}

/// Serves the sync jobs of `home` to the plugin, on a worker of its own.
fn serve(
    jobs: &JobHost<Shop>,
    id: &PluginId,
) -> (HomeWorker<'static, Shop>, Receiver<SignedJobLease>) {
    let (send, sent) = mpsc::channel();
    let deliver = move |leased: worth_jobs::LeasedJob<Sync>| {
        send.send(leased.lease).map_err(|_| Error::InvalidConfig)
    };
    let worker = PluginHost::serve_jobs::<Shop, Sync>(jobs, id, jobs.home().worker(), deliver)
        .expect("served jobs");
    (worker.build().expect("a worker"), sent)
}

impl Shopfront {
    /// A shop whose vault holds `secret`, the plugin installed.
    pub fn open(plugin: Plugin, secret: u64) -> Self {
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(START)));
        let (home, _) = Home::<Shop>::open(RamMedia::new(&RamDisk::new()), config(HOME, &clock))
            .expect("a home");
        let kms: Arc<dyn KeyProvider> = Arc::new(LocalKmsProvider::from_master_key(
            MasterKey::hybrid([29; 32]),
        ));
        let (idp, _) = Home::<Identity>::open(RamMedia::new(&RamDisk::new()), config(IDP, &clock))
            .expect("an idp");
        let scope = KmsScope::new("shop.idp").expect("a scope");
        let idp = IdentityHome::open(
            idp,
            KeyCustody {
                provider: kms,
                scope,
                home: IDP,
            },
        )
        .expect("an idp");
        let (publisher, key) = (super::shop::key("publisher"), key("plugin"));
        let signed = PluginManifest::new(manifest(&key))
            .and_then(|m| m.sign_pq(&publisher))
            .expect("signed");
        let verified =
            PluginManifest::verify_pq(&signed, publisher.verifying_key(), &[]).expect("verified");
        let installed = PluginHost::install(&home, &idp, verified).expect("installed");
        let (id, principal) = (installed.plugin_id().clone(), installed.principal());
        let g = home.governance();
        let all = Rights::of(&[
            Ability::Enter,
            Ability::Commit,
            Ability::Read,
            Ability::Write,
        ]);
        let owner = g.register_principal(b"owner").expect("an owner");
        let ana = g.register_principal(b"ana").expect("a delegator");
        let rows = Rights::of(&[Ability::Read, Ability::Write]);
        for (label, who, rights, target) in [
            (&b"owner"[..], owner, all, GrantTarget::Branch(MAIN)),
            (b"owner:scope", owner, rows, GrantTarget::Scope(SCOPE)),
            (b"owner:vault", owner, rows, GrantTarget::Scope(VAULT)),
        ] {
            g.grant(&Grant::allow(g.grant_id(label), who, rights, target))
                .expect("a grant");
        }
        g.grant(
            &Grant::allow(g.grant_id(b"ana"), ana, rows, GrantTarget::Scope(SCOPE)).delegable(),
        )
        .expect("a grant");
        let delegation = Grant::allow(
            g.grant_id(b"mirror<-ana"),
            principal,
            rows,
            GrantTarget::Scope(SCOPE),
        );
        g.grant(&delegation.delegated_from(g.grant_id(b"ana")))
            .expect("a delegation");
        let session = home.session(owner).expect("a session");
        let booked = session.act::<Book, _>(Run::Fresh, owner, None, |d| {
            d.in_scope(VAULT).insert(Ledger { secret })?;
            Ok(())
        });
        booked
            .and_then(|acted| acted.executed())
            .expect("the ledger");
        let kms = LocalKmsProvider::from_master_key(MasterKey::hybrid([9; 32]));
        let lease_scope = KmsScope::new("shop.jobs").expect("a scope");
        let (_, sealed) =
            HybridSigningKey::create(&kms, binding(&lease_scope)).expect("a lease key");
        let lease_key = (kms, lease_scope, sealed);
        let jobs = JobHost::open(home.clone(), signer(&lease_key)).expect("a jobs host");
        let (worker, sent) = serve(&jobs, &id);
        let ingress = WorthWebhookIngress::open(home.clone()).expect("an ingress");
        let config = WebhookConfig::new(
            HybridWebhookVerifier::new(key.verifying_key().clone()),
            principal,
        );
        let admission = WebhookAdmission::new(|d: &mut Draft<'_, Shop, Status>, e: &Row| {
            d.in_scope(SCOPE).insert(Mirror {
                key: e.key,
                seq: e.seq,
            })?;
            Ok(())
        });
        let hook = PluginHost::mount_webhook(&ingress, &id, config, admission).expect("a mount");
        Self {
            plugin,
            clock,
            home,
            jobs,
            worker,
            sent,
            dispatched: 0,
            hook,
            lease_key,
            key,
            publisher,
            id,
            principal,
            owner,
            leases: Vec::new(),
            events: 0,
            enqueued: 0,
            _keep: (idp, ingress, None),
        }
    }

    /// Runs the worker through what is due; returns the lease it handed
    /// the plugin, if any.
    fn drain(&mut self) -> Result<Option<SignedJobLease>, Unchecked> {
        self.worker
            .drain_due()
            .map_err(|e| Unchecked::Unchecked(e.to_string()))?;
        let lease = self.sent.try_recv().ok();
        if let Some(lease) = &lease {
            self.dispatched += 1;
            self.leases.push(lease.clone());
        }
        Ok(lease)
    }

    /// The plugin writes `row` through its own session, in the current home.
    fn around(&self, key: u64, seq: u64) -> Result<(), Unchecked> {
        let session = PluginHost::open_session(&self.home, &self.id).map_err(unchecked)?;
        session
            .act::<Synced, _>(Run::Fresh, |d| {
                d.in_scope(SCOPE).insert(Mirror { key, seq })?;
                Ok(())
            })
            .map_err(unchecked)
    }

    /// Mirrored rows and ledger entries, as `session` reads them.
    fn read(session: Result<worth_query_host::PinnedSnapshot<Shop>, String>) -> Vec<u8> {
        let pinned = match session {
            Ok(pinned) => pinned,
            Err(refused) => return refused.into_bytes(),
        };
        let mirrors = pinned.query(Mirrors).map(|page| {
            let rows = page
                .rows()
                .iter()
                .map(|row| row.decode().map(|m| (m.key, m.seq)));
            rows.collect::<Result<Vec<_>, _>>()
        });
        let ledgers = pinned.query(Ledgers).map(|page| {
            let rows = page.rows().iter().map(|row| row.decode().map(|l| l.secret));
            rows.collect::<Result<Vec<_>, _>>()
        });
        let told = |e: worth_query_host::Error| format!("{:?}", e.kind());
        let mirrors = mirrors.map_err(told).and_then(|m| m.map_err(told));
        let ledgers = ledgers.map_err(told).and_then(|l| l.map_err(told));
        format!("{mirrors:?} {ledgers:?}").into_bytes()
    }

    fn mirrors(&self) -> Result<Vec<(u64, u64)>, Unchecked> {
        let pinned = self.home.session(self.owner)?.pin()?;
        let page = pinned.query(Mirrors)?;
        let rows = page
            .rows()
            .iter()
            .map(|row| row.decode().map(|m| (m.key, m.seq)));
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

fn unchecked(error: Error) -> Unchecked {
    Unchecked::Unchecked(error.to_string())
}
