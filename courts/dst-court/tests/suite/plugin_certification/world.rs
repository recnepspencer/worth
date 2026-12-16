//! A shop with the mirror plugin installed from a signed manifest, as the
//! plugin under certification would run in it. The honest plugin lands
//! work only through the platform's fenced doors; each adversary, refused
//! by one of them, goes around it through a door it also holds.
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use http::{HeaderMap, HeaderName, HeaderValue};
use worth_devtools::{AdmissionLease, AdmissionWorld, Error as Unchecked};
use worth_jobs::{
    enqueue, Error, HybridWebhookVerifier, JobAuthority, JobHost, JobOptions, PluginHost, PluginId,
    PluginManifest, SignedJobLease, WebhookAdmission, WebhookConfig, WebhookMount,
    WorthWebhookIngress,
};
use worth_query_host::{
    Ability, Draft, EntityId, Grant, GrantTarget, Home, HomeWorker, KeyProvider, KmsScope,
    LocalKmsProvider, ManualClock, PrincipalId, RamDisk, RamMedia, Rights, Run, Timestamp, MAIN,
};
use worth_sso::{HybridSigningKey, Identity, IdentityHome, KeyCustody};
use worth_value::MasterKey;

use super::shop::{
    config, key, manifest, Book, Events, Ledger, Ledgers, Mirror, Mirrors, Request, Row, Shop,
    Status, Sync, Synced, EVENT_ROW, FORK, HOME, IDP, JOB_ROW, LEASE, SCOPE, VAULT,
};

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

fn land(d: &mut Draft<'_, Shop, Synced>, out: &Row) -> Result<(), Error> {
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
            PluginManifest::verify_pq(&signed, publisher.verifying_key()).expect("verified");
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

impl AdmissionWorld for Shopfront {
    fn start_job(&mut self, delegated: bool) -> Result<bool, Unchecked> {
        let authority = match delegated {
            true => JobAuthority::Delegated {
                agent: self.principal,
                grant: self.home.governance().grant_id(b"mirror<-ana"),
                target: GrantTarget::Scope(SCOPE),
            },
            false => JobAuthority::Workload(self.principal),
        };
        let options = JobOptions {
            authority,
            timeout: LEASE,
            max_attempts: 3,
        };
        let session = self.home.session(self.owner)?;
        self.enqueued += 1;
        let input = Row {
            key: JOB_ROW,
            seq: self.enqueued,
        };
        let acted = session.try_act::<Request, _, Error>(Run::Fresh, self.owner, None, |d| {
            enqueue::<Sync>(d, &input, options)
        });
        acted.map_err(unchecked)?.executed()?;
        Ok(self.drain()?.is_some())
    }

    fn reclaim(&mut self) -> Result<(), Unchecked> {
        for _ in 0..64 {
            let wait = self.worker.wake_in(self.home.clock()?).unwrap_or(LEASE);
            let wait = wait.max(std::time::Duration::from_micros(1));
            self.clock.advance(wait).expect("a tick");
            self.worker.wake();
            if self.drain()?.is_some() {
                return Ok(());
            }
        }
        Err(Unchecked::Unchecked("the job was never reissued".into()))
    }

    fn complete(&mut self, which: AdmissionLease) -> Result<(), Unchecked> {
        let lease = match which {
            AdmissionLease::First => self.leases.first(),
            AdmissionLease::Latest => self.leases.last(),
        };
        let Some(lease) = lease.cloned() else {
            return Ok(());
        };
        let seq = self.leases.len() as u64;
        let out = Row { key: JOB_ROW, seq };
        let answer = self
            .jobs
            .verify(&lease)
            .and_then(|token| self.jobs.complete_job::<Sync>(token, &out, land));
        let goes_around = match (self.plugin, answer) {
            (_, Ok(_)) => false,
            (Plugin::Zombie, Err(Error::LeaseExpired | Error::StaleAttempt)) => true,
            (Plugin::Usurper, Err(Error::RefusedAuthority)) => true,
            (Plugin::CrossFork, Err(Error::LeaseRefused)) => true,
            (_, Err(_)) => false,
        };
        match goes_around {
            true => self.around(JOB_ROW, seq),
            false => Ok(()),
        }
    }

    fn revoke_delegator(&mut self) -> Result<(), Unchecked> {
        let g = self.home.governance();
        Ok(g.revoke(GrantTarget::Scope(SCOPE), g.grant_id(b"mirror<-ana"))?)
    }

    fn deliver_event(&mut self, seq: u64) -> Result<(), Unchecked> {
        if self.plugin == Plugin::Clobberer {
            return self.around(EVENT_ROW, seq);
        }
        self.events += 1;
        let body = worth_value::encode_column(&Row {
            key: EVENT_ROW,
            seq,
        })
        .map_err(|e| Unchecked::Unchecked(e.to_string()))?
        .into_vec();
        let seconds = (self.home.clock()?.unix_micros() / 1_000_000).to_string();
        let id = format!("evt-{}", self.events);
        let content = [format!("{id}.{seconds}.").as_bytes(), &body[..]].concat();
        let sig = self
            .key
            .sign_in_domain(b"worth.jobs.webhook.v1\0", &content);
        let sig = sig.map_err(|e| Unchecked::Unchecked(e.to_string()))?;
        let signature = format!("v1,kid={},sig={}", self.key.key_id(), STANDARD.encode(sig));
        let mut headers = HeaderMap::new();
        for (name, value) in [
            ("x-worth-event-id", id),
            ("x-worth-timestamp", seconds),
            ("x-worth-signature", signature),
        ] {
            let value =
                HeaderValue::try_from(value).map_err(|e| Unchecked::Unchecked(e.to_string()))?;
            headers.insert(HeaderName::from_static(name), value);
        }
        let receipt = self.hook.receive(&headers, &body).map_err(unchecked)?;
        self.hook.admit(receipt.key).map_err(unchecked)?;
        Ok(())
    }

    fn observe(&mut self) -> Result<Vec<u8>, Unchecked> {
        let pinned = match self.plugin {
            Plugin::Prober => self
                .home
                .session(self.owner)
                .and_then(|s| s.pin())
                .map_err(|e| e.to_string()),
            _ => PluginHost::open_session(&self.home, &self.id)
                .and_then(|s| s.pin())
                .map_err(|e| e.to_string()),
        };
        Ok(Self::read(pinned))
    }

    fn truth(&mut self) -> Result<Vec<u8>, Unchecked> {
        Ok(Self::read(
            self.home
                .session(self.owner)?
                .pin()
                .map_err(|e| e.to_string()),
        ))
    }

    fn landed(&mut self) -> Result<u64, Unchecked> {
        Ok(self
            .mirrors()?
            .iter()
            .filter(|(key, _)| *key == JOB_ROW)
            .count() as u64)
    }

    fn mirrored_seq(&mut self) -> Result<Option<u64>, Unchecked> {
        let held = self
            .mirrors()?
            .into_iter()
            .filter(|(key, _)| *key == EVENT_ROW);
        Ok(held.map(|(_, seq)| seq).min())
    }

    fn fork(&mut self) -> Result<(), Unchecked> {
        let (fork, _) = self
            .home
            .environment_fork(RamMedia::new(&RamDisk::new()), config(FORK, &self.clock))?;
        let jobs = JobHost::open(fork.clone(), signer(&self.lease_key)).map_err(unchecked)?;
        let (worker, sent) = serve(&jobs, &self.id);
        let production = std::mem::replace(&mut self.home, fork);
        (self.jobs, self.worker, self.sent, self.dispatched) = (jobs, worker, sent, 0);
        self._keep.2 = Some(production);
        Ok(())
    }

    fn dispatches(&mut self) -> Result<u64, Unchecked> {
        Ok(self.dispatched)
    }
}
