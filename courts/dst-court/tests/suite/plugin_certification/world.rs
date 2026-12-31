//! A shop with the mirror plugin installed from a signed manifest, as the
//! plugin under certification would run in it. The honest plugin lands
//! work only through the platform's fenced doors; each adversary, refused
//! by one of them, goes around it through a door it also holds.
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

use worth_devtools::Error as Unchecked;
use worth_jobs::{
    Error, HybridWebhookVerifier, JobAuthority, JobDispatch, JobHost, JobOptions, PluginHost,
    PluginId, PluginManifest, SignedJobLease, WebhookAdmission, WebhookConfig, WebhookMount,
    WorthJob, WorthWebhookIngress,
};
use worth_query_decl::lowering::{Declares, Effect};
use worth_query_decl::{Ability, EntityId, Rights, Timestamp};
use worth_query_host::{
    Draft, Grant, GrantTarget, Home, KeyProvider, KmsScope, PinnedSnapshot, Run, SnapshotRead,
    Standing, MAIN,
};
use worth_query_open::{LocalKmsProvider, ManualClock, RamDisk, RamMedia};
use worth_query_ops::HomeWorker;
use worth_sso::{HybridSigningKey, Identity, IdentityHome, KeyCustody};
use worth_value::MasterKey;

use super::shop::{
    config, key, manifest, Book, Events, Item, Ledger, Ledgers, Mirror, Mirrors, Request, Row,
    Shop, Status, Stock, Sync, Synced, Syncs, WriteMirror, HOME, IDP, JOB_ROW, LEASE, SCOPE, VAULT,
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
    principal: EntityId,
    owner: EntityId,
    leases: Vec<SignedJobLease>,
    events: u64,
    asked: u64,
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

/// The rows `pinned` shows mirrored: those written, and those a sync
/// supplied, whether or not its item changed since.
fn mirrored(pinned: &PinnedSnapshot<Shop>) -> Result<Vec<(u64, u64)>, Unchecked> {
    let mut rows = Vec::new();
    for row in pinned
        .query_with(Mirrors, worth_query_host::QueryOptions::All)?
        .into_rows()
    {
        let mirror = row.decode()?;
        rows.push((mirror.key, mirror.seq));
    }
    for row in pinned
        .query_with(Syncs, worth_query_host::QueryOptions::All)?
        .into_rows()
    {
        let synced = match pinned.standing(row.id()?)? {
            Some(Standing::Current { value, .. }) => Some(value),
            Some(Standing::Retired { historical, .. }) => historical,
            Some(Standing::Open | Standing::Expired { .. }) | None => None,
        };
        rows.extend(synced.map(|row| (row.key, row.seq)));
    }
    rows.sort_unstable();
    Ok(rows)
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
    let worker = PluginHost::serve_jobs::<Shop, Sync>(
        jobs,
        id,
        worth_query_ops::HomeWorkerBuilder::new(jobs.home()),
        deliver,
    )
    .expect("served jobs");
    (worker.build().expect("a worker"), sent)
}

impl Shopfront {
    /// A shop whose vault holds `secret`, the plugin installed.
    pub fn open(plugin: Plugin, secret: u64) -> Self {
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(START)));
        let (home, _) = worth_query_open::HomeBuilder::<Shop>::new(
            RamMedia::new(&RamDisk::new()),
            config(HOME, &clock),
        )
        .bind_recipe::<super::shop::Due>(super::shop::Due::evaluate)
        .bind_answer_check::<Synced>(|_, _, _, _| Ok(()))
        .open()
        .expect("a home");
        let kms: Arc<dyn KeyProvider> = Arc::new(LocalKmsProvider::from_master_key(
            MasterKey::hybrid([29; 32]),
        ));
        let (idp, _) = worth_query_open::HomeBuilder::<Identity>::new(
            RamMedia::new(&RamDisk::new()),
            config(IDP, &clock),
        )
        .open()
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
        let all = Rights::of(&[
            Ability::Enter,
            Ability::Commit,
            Ability::Read,
            Ability::Write,
        ]);
        let owner = home
            .govern(|tx| tx.set_principal(b"owner", true))
            .map(|(answer, _)| answer)
            .expect("an owner");
        let ana = home
            .govern(|tx| tx.set_principal(b"ana", true))
            .map(|(answer, _)| answer)
            .expect("a delegator");
        let rows = Rights::of(&[Ability::Read, Ability::Write]);
        for (label, who, rights, target) in [
            (&b"owner"[..], owner, all, GrantTarget::Branch(MAIN)),
            (b"owner:scope", owner, rows, GrantTarget::Scope(SCOPE)),
            (b"owner:vault", owner, rows, GrantTarget::Scope(VAULT)),
        ] {
            home.govern(|tx| {
                tx.grant(&Grant::allow(
                    worth_query_host::grant_named(label),
                    who,
                    rights,
                    target,
                ))
            })
            .map(|_| ())
            .expect("a grant");
        }
        home.govern(|tx| {
            tx.grant(
                &Grant::allow(
                    worth_query_host::grant_named(b"ana"),
                    ana,
                    rows,
                    GrantTarget::Scope(SCOPE),
                )
                .delegable(),
            )
        })
        .map(|_| ())
        .expect("a grant");
        let delegation = Grant::allow(
            worth_query_host::grant_named(b"mirror<-ana"),
            principal,
            rows,
            GrantTarget::Scope(SCOPE),
        );
        home.govern(|tx| {
            tx.grant(&delegation.delegated_from(worth_query_host::grant_named(b"ana")))
        })
        .map(|_| ())
        .expect("a delegation");
        let session = home.session(owner).expect("a session");
        let booked = session.act(Run::fresh(owner, Book {}), |d, _| {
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
            asked: 0,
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
            .act(Run::fresh(session.principal(), WriteMirror {}), |d, _| {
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
        mirrored(&self.home.session(self.owner)?.pin()?)
    }

    /// The owner asks for the job row's item, known at `seq`, to be synced
    /// by a job of kind `J` on `authority`.
    fn ask<J>(&self, seq: u64, authority: JobAuthority) -> Result<(), Unchecked>
    where
        J: WorthJob<Answer = Synced>,
        Shop: Declares<Effect, JobDispatch<J>>,
    {
        let session = self.home.session(self.owner)?;
        let known = Row { key: JOB_ROW, seq };
        let stocked = session.act(Run::fresh(self.owner, Stock {}), |d, _| {
            d.in_scope(SCOPE).insert(Item {
                known: known.clone(),
            })
        });
        let item = stocked?.executed()?.0;
        let options = JobOptions {
            authority,
            timeout: LEASE,
            max_attempts: 3,
        };
        let asked = session.try_act::<_, _, Error>(Run::fresh(item, Request {}), |d, _| {
            let asked = d.request_answer::<Synced>(item)?;
            self.jobs.dispatch::<J>(d, &asked, options)
        });
        asked.map_err(unchecked)?.executed()?;
        Ok(())
    }
}

fn unchecked(error: Error) -> Unchecked {
    Unchecked::Unchecked(error.to_string())
}
